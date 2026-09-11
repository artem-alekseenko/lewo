//! Graceful shutdown and drain (T276, ADR-0006).
//!
//! Termination refuses new work, completes bounded HTTP requests, stops worker
//! claims, flushes telemetry within a fixed timeout, and returns so the process
//! can exit. HTTP route assembly, worker task spawn, pool close, and
//! `main.rs` wiring remain later composition tasks.

use std::future::Future;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use thiserror::Error;
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::http::health::{ReadinessHandle, ReadinessState};
use crate::observability::signals::ObservabilitySignals;
use crate::observability::telemetry::{DEFAULT_OTEL_EXPORT_TIMEOUT_SECS, TelemetryRuntime};
use crate::workers::{ExperimentAnalysisWorkerStop, OutboxWorkerStop, RetentionWorkerStop};

/// Fixed bound for completing in-flight HTTP work after termination.
pub const DEFAULT_DRAIN_TIMEOUT: Duration = Duration::from_secs(30);

/// Fixed bound for flushing OTLP traces/metrics during drain.
pub const DEFAULT_TELEMETRY_FLUSH_TIMEOUT: Duration =
    Duration::from_secs(DEFAULT_OTEL_EXPORT_TIMEOUT_SECS);

/// Result of a bounded drain step. Timed-out drain still proceeds to exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DrainOutcome {
    Completed,
    TimedOut,
}

/// HTTP serve failed after the listener was already bound.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DrainServeError {
    #[error("http serve failed")]
    Serve,
}

/// Cooperative stop handles for registered workers (T045 descriptor order).
///
/// Drain requests stop in reverse registration order: retention, then
/// experiment-analysis, then outbox. Construction does not spawn tasks.
#[derive(Clone, Debug, Default)]
pub struct WorkerClaimStops {
    outbox: Option<OutboxWorkerStop>,
    experiment_analysis: Option<ExperimentAnalysisWorkerStop>,
    retention: Option<RetentionWorkerStop>,
}

impl WorkerClaimStops {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with_outbox(mut self, stop: OutboxWorkerStop) -> Self {
        self.outbox = Some(stop);
        self
    }

    #[must_use]
    pub fn with_experiment_analysis(mut self, stop: ExperimentAnalysisWorkerStop) -> Self {
        self.experiment_analysis = Some(stop);
        self
    }

    #[must_use]
    pub fn with_retention(mut self, stop: RetentionWorkerStop) -> Self {
        self.retention = Some(stop);
        self
    }

    /// Stop new worker claims. Safe when no workers are attached.
    pub fn request_stop(&self) {
        if let Some(stop) = &self.retention {
            stop.request_stop();
        }
        if let Some(stop) = &self.experiment_analysis {
            stop.request_stop();
        }
        if let Some(stop) = &self.outbox {
            stop.request_stop();
        }
    }
}

/// Cloneable drain controller: refuse new work, stop claims, bound HTTP drain.
#[derive(Clone, Debug)]
pub struct ProcessDrain {
    readiness: ReadinessHandle,
    worker_stops: WorkerClaimStops,
    timeout: Duration,
}

impl ProcessDrain {
    #[must_use]
    pub fn new(readiness: ReadinessHandle) -> Self {
        Self {
            readiness,
            worker_stops: WorkerClaimStops::new(),
            timeout: DEFAULT_DRAIN_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_worker_stops(mut self, worker_stops: WorkerClaimStops) -> Self {
        self.worker_stops = worker_stops;
        self
    }

    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    #[must_use]
    pub fn timeout(&self) -> Duration {
        self.timeout
    }

    /// Mark `/ready` not-ready, stop worker claims, and record drain start.
    pub async fn begin(&self) {
        self.readiness
            .set(ReadinessState::not_ready_shutting_down())
            .await;
        self.worker_stops.request_stop();
        ObservabilitySignals::process().record_graceful_shutdown();
    }

    /// Wait for SIGINT/SIGTERM, then [`begin`].
    pub async fn wait_for_termination(&self) {
        termination_signal().await;
        self.begin().await;
    }

    /// Future for `axum::serve(...).with_graceful_shutdown(...)`.
    pub fn shutdown_on<F>(&self, trigger: F) -> impl Future<Output = ()> + Send
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let drain = self.clone();
        async move {
            trigger.await;
            drain.begin().await;
        }
    }

    /// Flush and shut the telemetry pipeline. Collector outage never fails drain.
    pub async fn flush_telemetry(&self, telemetry: TelemetryRuntime) -> DrainOutcome {
        flush_telemetry_bounded(telemetry, telemetry_flush_timeout(self.timeout)).await
    }
}

/// Wait for process termination (SIGINT or SIGTERM).
pub async fn termination_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

/// Flush traces/metrics then shut exporters. Timeout or collector failure still succeeds.
///
/// Exporter shutdown is uninterruptible once started, so it runs on a dedicated OS
/// thread rather than Tokio `spawn_blocking`. Timing out only a `JoinHandle` to a
/// blocking-pool task would leave that work running and delay runtime/process exit.
/// After `timeout` the OS thread is abandoned so drain can return and the Tokio
/// runtime can shut down.
pub async fn flush_telemetry_bounded(
    telemetry: TelemetryRuntime,
    timeout: Duration,
) -> DrainOutcome {
    complete_or_abandon_blocking(timeout, move || telemetry.shutdown()).await
}

/// Run uninterruptible blocking work off the Tokio blocking pool.
///
/// Completes when `work` returns, or returns [`DrainOutcome::TimedOut`] at
/// `timeout` without joining the worker thread.
async fn complete_or_abandon_blocking<F>(timeout: Duration, work: F) -> DrainOutcome
where
    F: FnOnce() + Send + 'static,
{
    let (done_tx, done_rx) = oneshot::channel();
    let worker = std::thread::Builder::new()
        .name("telemetry-drain".into())
        .spawn(move || {
            work();
            let _ = done_tx.send(());
        });
    match worker {
        Ok(handle) => {
            // Detach immediately. Joining after timeout would reintroduce an unbounded wait.
            drop(handle);
        }
        Err(_) => return DrainOutcome::Completed,
    }
    match tokio::time::timeout(timeout, done_rx).await {
        Ok(Ok(())) => DrainOutcome::Completed,
        Ok(Err(_)) => DrainOutcome::Completed,
        Err(_) => DrainOutcome::TimedOut,
    }
}

/// Serve `router` until `trigger`, then drain in-flight requests up to the drain timeout.
///
/// On termination this marks readiness shutting-down and stops worker claims before
/// Axum stops accepting. Telemetry flush is separate so callers can close pools first.
pub async fn serve_until_drained(
    listener: TcpListener,
    router: Router,
    drain: ProcessDrain,
    trigger: impl Future<Output = ()> + Send + 'static,
) -> Result<DrainOutcome, DrainServeError> {
    let (draining_tx, draining_rx) = oneshot::channel();
    let timeout = drain.timeout();
    let drain_for_shutdown = drain.clone();
    let shutdown = async move {
        trigger.await;
        drain_for_shutdown.begin().await;
        let _ = draining_tx.send(());
    };
    let server = axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown);

    tokio::select! {
        result = server => {
            result.map_err(|_| DrainServeError::Serve)?;
            Ok(DrainOutcome::Completed)
        }
        () = async {
            let _ = draining_rx.await;
            tokio::time::sleep(timeout).await;
        } => Ok(DrainOutcome::TimedOut)
    }
}

fn telemetry_flush_timeout(drain_timeout: Duration) -> Duration {
    drain_timeout.min(DEFAULT_TELEMETRY_FLUSH_TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::health::{REASON_SHUTTING_DOWN, health_routes};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use axum::routing::get;
    use http_body_util::BodyExt;
    use std::sync::Arc;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::Notify;
    use tower::ServiceExt;

    use crate::config::MapSettingsSource;
    use crate::observability::telemetry::TelemetrySettings;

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

    async fn live_status(router: Router) -> StatusCode {
        let response = router
            .oneshot(
                Request::builder()
                    .uri("/live")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        response.status()
    }

    async fn wait_listening(addr: SocketAddr) {
        for _ in 0..100 {
            if TcpStream::connect(addr).await.is_ok() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("listener did not accept {addr}");
    }

    async fn http_get(addr: SocketAddr, path: &str) -> std::io::Result<(u16, String)> {
        let mut stream = TcpStream::connect(addr).await?;
        let request =
            format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).await?;
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await?;
        let text = String::from_utf8_lossy(&buf).into_owned();
        let status = text
            .split_whitespace()
            .nth(1)
            .and_then(|token| token.parse().ok())
            .unwrap_or(0);
        Ok((status, text))
    }

    #[tokio::test]
    async fn begin_refuses_new_work_and_keeps_liveness() {
        let readiness = ReadinessHandle::new(ReadinessState::Ready);
        let drain = ProcessDrain::new(readiness.clone());
        drain.begin().await;

        let state = readiness.get().await;
        assert!(!state.is_ready());
        assert_eq!(state.reason(), Some(REASON_SHUTTING_DOWN));

        let live = live_status(health_routes(readiness.clone())).await;
        assert_eq!(live, StatusCode::OK);
        let (ready_status, body) = ready_json(health_routes(readiness)).await;
        assert_eq!(ready_status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(body["status"], "not_ready");
        assert_eq!(body["reason"], REASON_SHUTTING_DOWN);
    }

    #[test]
    fn worker_claim_stops_request_all_attached_handles() {
        let outbox = OutboxWorkerStop::new();
        let analysis = ExperimentAnalysisWorkerStop::new();
        let retention = RetentionWorkerStop::new();
        WorkerClaimStops::new()
            .with_outbox(outbox.clone())
            .with_experiment_analysis(analysis.clone())
            .with_retention(retention.clone())
            .request_stop();
        assert!(outbox.is_stop_requested());
        assert!(analysis.is_stop_requested());
        assert!(retention.is_stop_requested());
    }

    #[test]
    fn worker_claim_stops_without_workers_do_not_panic() {
        WorkerClaimStops::new().request_stop();
        let outbox = OutboxWorkerStop::new();
        WorkerClaimStops::new()
            .with_outbox(outbox.clone())
            .request_stop();
        assert!(outbox.is_stop_requested());
    }

    #[tokio::test]
    async fn begin_stops_worker_claims() {
        let outbox = OutboxWorkerStop::new();
        let analysis = ExperimentAnalysisWorkerStop::new();
        let retention = RetentionWorkerStop::new();
        let readiness = ReadinessHandle::new(ReadinessState::Ready);
        let drain = ProcessDrain::new(readiness).with_worker_stops(
            WorkerClaimStops::new()
                .with_outbox(outbox.clone())
                .with_experiment_analysis(analysis.clone())
                .with_retention(retention.clone()),
        );
        drain.begin().await;
        assert!(outbox.is_stop_requested());
        assert!(analysis.is_stop_requested());
        assert!(retention.is_stop_requested());
    }

    #[tokio::test]
    async fn serve_drains_in_flight_request_then_stops_accepting() {
        let entered = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let hold_entered = entered.clone();
        let hold_release = release.clone();
        let router = Router::new().route(
            "/hold",
            get(move || {
                let entered = hold_entered.clone();
                let release = hold_release.clone();
                async move {
                    entered.notify_one();
                    release.notified().await;
                    StatusCode::OK
                }
            }),
        );
        let readiness = ReadinessHandle::new(ReadinessState::Ready);
        let drain = ProcessDrain::new(readiness.clone()).with_timeout(Duration::from_secs(5));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (trigger_tx, trigger_rx) = oneshot::channel::<()>();
        let server = tokio::spawn(serve_until_drained(listener, router, drain, async move {
            let _ = trigger_rx.await;
        }));
        wait_listening(addr).await;

        let client = tokio::spawn(async move { http_get(addr, "/hold").await });
        entered.notified().await;
        trigger_tx.send(()).expect("trigger");

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(readiness.get().await.reason(), Some(REASON_SHUTTING_DOWN));

        release.notify_one();
        let (status, _) = client.await.expect("join").expect("hold response");
        assert_eq!(status, 200);
        let outcome = server.await.expect("server join").expect("serve");
        assert_eq!(outcome, DrainOutcome::Completed);
        assert!(http_get(addr, "/hold").await.is_err());
    }

    #[tokio::test]
    async fn serve_times_out_stuck_in_flight_work() {
        let entered = Arc::new(Notify::new());
        let hold_entered = entered.clone();
        let router = Router::new().route(
            "/hold",
            get(move || {
                let entered = hold_entered.clone();
                async move {
                    entered.notify_one();
                    std::future::pending::<()>().await;
                    StatusCode::OK
                }
            }),
        );
        let readiness = ReadinessHandle::new(ReadinessState::Ready);
        let drain = ProcessDrain::new(readiness).with_timeout(Duration::from_millis(75));
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (trigger_tx, trigger_rx) = oneshot::channel::<()>();
        let started = std::time::Instant::now();
        let server = tokio::spawn(serve_until_drained(listener, router, drain, async move {
            let _ = trigger_rx.await;
        }));
        wait_listening(addr).await;
        let _client = tokio::spawn(async move { http_get(addr, "/hold").await });
        entered.notified().await;
        trigger_tx.send(()).expect("trigger");
        let outcome = server.await.expect("server join").expect("serve");
        assert_eq!(outcome, DrainOutcome::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[tokio::test]
    async fn telemetry_flush_does_not_fail_when_collector_is_down() {
        let settings = TelemetrySettings::from_source(
            &MapSettingsSource::new().with("LEWO_OTEL_OTLP_ENDPOINT", "http://127.0.0.1:1"),
        )
        .expect("settings");
        let runtime = TelemetryRuntime::build(&settings).expect("build");
        let outcome = flush_telemetry_bounded(runtime, Duration::from_secs(5)).await;
        assert_eq!(outcome, DrainOutcome::Completed);
    }

    #[tokio::test]
    async fn telemetry_flush_times_out_non_completing_shutdown() {
        let started = std::time::Instant::now();
        let outcome = complete_or_abandon_blocking(Duration::from_millis(50), || {
            std::thread::park();
        })
        .await;
        assert_eq!(outcome, DrainOutcome::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn hung_telemetry_shutdown_does_not_block_runtime_drop() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        let started = std::time::Instant::now();
        let outcome = runtime.block_on(complete_or_abandon_blocking(
            Duration::from_millis(40),
            || {
                std::thread::park();
            },
        ));
        assert_eq!(outcome, DrainOutcome::TimedOut);
        drop(runtime);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn telemetry_flush_timeout_is_capped_at_export_bound() {
        assert_eq!(
            telemetry_flush_timeout(Duration::from_secs(30)),
            DEFAULT_TELEMETRY_FLUSH_TIMEOUT
        );
        assert_eq!(
            telemetry_flush_timeout(Duration::from_millis(20)),
            Duration::from_millis(20)
        );
    }
}
