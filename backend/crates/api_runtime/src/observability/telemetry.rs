//! JSON stdout tracing and OTLP traces/metrics pipeline (T272).
//!
//! Authoritative application logs are structured JSON on stdout (ADR-0006). Traces and
//! metrics export over OTLP HTTP/protobuf to the local collector. The OpenTelemetry log
//! signal is not used. Export runs on a bounded background pipeline so collector outage
//! never fails a product request. Callers flush and shut this runtime down during later
//! graceful drain.

use std::collections::HashMap;
use std::fmt;
use std::io;
use std::time::Duration;

use opentelemetry::global;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_otlp::{
    MetricExporter, Protocol, SpanExporter, WithExportConfig, WithHttpConfig,
};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::metrics::SdkMeterProvider;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use opentelemetry_sdk::trace::SdkTracerProvider;
use thiserror::Error;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use url::Url;

use crate::config::settings::SettingsSource;

/// Default OTLP HTTP/protobuf collector base URL (port 4318). Signal paths are derived.
pub const DEFAULT_OTLP_ENDPOINT: &str = "http://127.0.0.1:4318";

/// OTLP/HTTP traces path appended to the validated collector base URL.
const OTLP_HTTP_TRACES_PATH: &str = "/v1/traces";

/// OTLP/HTTP metrics path appended to the validated collector base URL.
const OTLP_HTTP_METRICS_PATH: &str = "/v1/metrics";

/// Default OpenTelemetry `service.name`.
pub const DEFAULT_OTEL_SERVICE_NAME: &str = "api_runtime";

/// Default per-export timeout for OTLP HTTP (seconds).
pub const DEFAULT_OTEL_EXPORT_TIMEOUT_SECS: u64 = 5;

/// Maximum accepted per-export timeout (seconds).
pub const MAX_OTEL_EXPORT_TIMEOUT_SECS: u64 = 30;

/// Maximum accepted `service.name` length.
pub const MAX_OTEL_SERVICE_NAME_LEN: usize = 64;

const KEY_OTLP_ENDPOINT: &str = "LEWO_OTEL_OTLP_ENDPOINT";
const KEY_SERVICE_NAME: &str = "LEWO_OTEL_SERVICE_NAME";
const KEY_EXPORT_TIMEOUT: &str = "LEWO_OTEL_EXPORT_TIMEOUT_SECS";

/// Fail-closed telemetry configuration / pipeline errors.
///
/// Messages name setting keys or generic failure classes. They never echo credentials,
/// header values, or other secrets.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TelemetryError {
    #[error("invalid setting {setting}: {reason}")]
    Invalid {
        setting: &'static str,
        reason: &'static str,
    },
    #[error("failed to build OTLP exporter")]
    ExporterBuild,
    #[error("failed to initialize tracing subscriber")]
    SubscriberInit,
}

/// Immutable OTLP / JSON-log settings for the process telemetry pipeline.
#[derive(Clone, PartialEq, Eq)]
pub struct TelemetrySettings {
    pub otlp_endpoint: Url,
    pub service_name: String,
    pub export_timeout: Duration,
}

impl fmt::Debug for TelemetrySettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetrySettings")
            .field("otlp_endpoint", &self.otlp_endpoint.as_str())
            .field("service_name", &self.service_name)
            .field("export_timeout", &self.export_timeout)
            .finish()
    }
}

impl TelemetrySettings {
    /// Load telemetry settings from a deterministic source. Missing keys use local-collector
    /// defaults. Present but invalid values fail closed.
    pub fn from_source(source: &dyn SettingsSource) -> Result<Self, TelemetryError> {
        let otlp_endpoint = parse_otlp_endpoint(source)?;
        let service_name = parse_service_name(source)?;
        let timeout_secs = parse_timeout_secs(source)?;
        Ok(Self {
            otlp_endpoint,
            service_name,
            export_timeout: Duration::from_secs(timeout_secs),
        })
    }
}

/// Process telemetry pipeline: JSON stdout logs plus OTLP traces and metrics.
pub struct TelemetryRuntime {
    tracer_provider: SdkTracerProvider,
    meter_provider: SdkMeterProvider,
}

impl fmt::Debug for TelemetryRuntime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetryRuntime")
            .field("tracer_provider", &"SdkTracerProvider")
            .field("meter_provider", &"SdkMeterProvider")
            .finish()
    }
}

impl TelemetryRuntime {
    /// Construct the OTLP trace and metric providers without installing a global subscriber.
    ///
    /// Exporters are bounded and non-blocking for product work: spans and metrics are queued
    /// on the SDK batch/periodic pipelines. Collector unavailability is not returned to the
    /// caller.
    pub fn build(settings: &TelemetrySettings) -> Result<Self, TelemetryError> {
        let resource = Resource::builder()
            .with_service_name(settings.service_name.clone())
            .build();
        let span_exporter = otlp_span_exporter(settings)?;
        let metric_exporter = otlp_metric_exporter(settings)?;
        let tracer_provider = SdkTracerProvider::builder()
            .with_resource(resource.clone())
            .with_batch_exporter(span_exporter)
            .build();
        let meter_provider = SdkMeterProvider::builder()
            .with_resource(resource)
            .with_periodic_exporter(metric_exporter)
            .build();
        Ok(Self {
            tracer_provider,
            meter_provider,
        })
    }

    /// Build providers, install W3C trace-context propagation, and initialize the process
    /// tracing subscriber: JSON stdout plus the OpenTelemetry tracing layer. Does not attach
    /// an OpenTelemetry log exporter.
    pub fn install(settings: &TelemetrySettings) -> Result<Self, TelemetryError> {
        let runtime = Self::build(settings)?;
        global::set_tracer_provider(runtime.tracer_provider.clone());
        global::set_meter_provider(runtime.meter_provider.clone());
        global::set_text_map_propagator(TraceContextPropagator::new());

        let tracer = runtime
            .tracer_provider
            .tracer(settings.service_name.clone());
        let otel_layer = tracing_opentelemetry::layer().with_tracer(tracer);
        let env_filter =
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));

        tracing_subscriber::registry()
            .with(env_filter)
            .with(otel_layer)
            .with(json_stdout_layer())
            .try_init()
            .map_err(|_| TelemetryError::SubscriberInit)?;

        Ok(runtime)
    }

    /// Flush queued traces and metrics. Export errors are swallowed so drain never fails
    /// product shutdown solely because the collector is unavailable.
    pub fn flush(&self) {
        let _ = self.tracer_provider.force_flush();
        let _ = self.meter_provider.force_flush();
    }

    /// Flush and shut down exporters. Safe to call when the collector is down.
    pub fn shutdown(self) {
        self.flush();
        let _ = self.tracer_provider.shutdown();
        let _ = self.meter_provider.shutdown();
    }

    #[must_use]
    pub fn tracer_provider(&self) -> &SdkTracerProvider {
        &self.tracer_provider
    }

    #[must_use]
    pub fn meter_provider(&self) -> &SdkMeterProvider {
        &self.meter_provider
    }
}

fn json_stdout_layer<S>() -> tracing_subscriber::fmt::Layer<
    S,
    tracing_subscriber::fmt::format::JsonFields,
    tracing_subscriber::fmt::format::Format<tracing_subscriber::fmt::format::Json>,
    fn() -> io::Stdout,
>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
{
    json_layer(io::stdout)
}

fn json_layer<S, W>(
    writer: W,
) -> tracing_subscriber::fmt::Layer<
    S,
    tracing_subscriber::fmt::format::JsonFields,
    tracing_subscriber::fmt::format::Format<tracing_subscriber::fmt::format::Json>,
    W,
>
where
    S: tracing::Subscriber + for<'span> tracing_subscriber::registry::LookupSpan<'span>,
    W: for<'writer> tracing_subscriber::fmt::MakeWriter<'writer> + 'static,
{
    tracing_subscriber::fmt::layer()
        .json()
        .with_ansi(false)
        .with_current_span(true)
        .with_span_list(true)
        .with_target(true)
        .with_level(true)
        .with_file(false)
        .with_line_number(false)
        .with_writer(writer)
}

fn otlp_span_exporter(settings: &TelemetrySettings) -> Result<SpanExporter, TelemetryError> {
    let endpoint = otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_TRACES_PATH);
    SpanExporter::builder()
        .with_http()
        .with_endpoint(endpoint.as_str())
        .with_protocol(Protocol::HttpBinary)
        .with_timeout(settings.export_timeout)
        .with_headers(HashMap::new())
        .build()
        .map_err(|_| TelemetryError::ExporterBuild)
}

fn otlp_metric_exporter(settings: &TelemetrySettings) -> Result<MetricExporter, TelemetryError> {
    let endpoint = otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_METRICS_PATH);
    MetricExporter::builder()
        .with_http()
        .with_endpoint(endpoint.as_str())
        .with_protocol(Protocol::HttpBinary)
        .with_timeout(settings.export_timeout)
        .with_headers(HashMap::new())
        .build()
        .map_err(|_| TelemetryError::ExporterBuild)
}

/// Derive a signal-specific OTLP/HTTP URL from a validated collector base.
///
/// `opentelemetry-otlp` 0.32 does not append `/v1/traces` or `/v1/metrics` when
/// `with_endpoint` is set programmatically, so the application must supply those
/// paths. The configured setting remains the collector root, never a signal URL.
fn otlp_http_signal_url(base: &Url, signal_path: &str) -> Url {
    let mut endpoint = base.clone();
    endpoint.set_path(signal_path);
    endpoint
}

fn parse_otlp_endpoint(source: &dyn SettingsSource) -> Result<Url, TelemetryError> {
    let raw = match source.get(KEY_OTLP_ENDPOINT) {
        None => DEFAULT_OTLP_ENDPOINT.to_owned(),
        Some(value) => value,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "must not be empty",
        });
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "contains control characters",
        });
    }
    let url = Url::parse(trimmed).map_err(|_| TelemetryError::Invalid {
        setting: KEY_OTLP_ENDPOINT,
        reason: "malformed URL",
    })?;
    match url.scheme() {
        "http" | "https" => {}
        _ => {
            return Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "must use http or https",
            });
        }
    }
    if url.host_str().is_none() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "missing host",
        });
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "userinfo is not allowed",
        });
    }
    if url.fragment().is_some() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "fragment is not allowed",
        });
    }
    if url.query().is_some() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "query is not allowed",
        });
    }
    if url.path() != "/" && !url.path().is_empty() {
        return Err(TelemetryError::Invalid {
            setting: KEY_OTLP_ENDPOINT,
            reason: "must be a collector base URL",
        });
    }
    Ok(url)
}

fn parse_service_name(source: &dyn SettingsSource) -> Result<String, TelemetryError> {
    let raw = match source.get(KEY_SERVICE_NAME) {
        None => DEFAULT_OTEL_SERVICE_NAME.to_owned(),
        Some(value) => value,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TelemetryError::Invalid {
            setting: KEY_SERVICE_NAME,
            reason: "must not be empty",
        });
    }
    if trimmed.len() > MAX_OTEL_SERVICE_NAME_LEN {
        return Err(TelemetryError::Invalid {
            setting: KEY_SERVICE_NAME,
            reason: "out of range",
        });
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(TelemetryError::Invalid {
            setting: KEY_SERVICE_NAME,
            reason: "contains control characters",
        });
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(TelemetryError::Invalid {
            setting: KEY_SERVICE_NAME,
            reason: "invalid service name",
        });
    }
    Ok(trimmed.to_owned())
}

fn parse_timeout_secs(source: &dyn SettingsSource) -> Result<u64, TelemetryError> {
    let raw = match source.get(KEY_EXPORT_TIMEOUT) {
        None => return Ok(DEFAULT_OTEL_EXPORT_TIMEOUT_SECS),
        Some(value) => value,
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(TelemetryError::Invalid {
            setting: KEY_EXPORT_TIMEOUT,
            reason: "must not be empty",
        });
    }
    let value = trimmed
        .parse::<u64>()
        .map_err(|_| TelemetryError::Invalid {
            setting: KEY_EXPORT_TIMEOUT,
            reason: "invalid number",
        })?;
    if value == 0 || value > MAX_OTEL_EXPORT_TIMEOUT_SECS {
        return Err(TelemetryError::Invalid {
            setting: KEY_EXPORT_TIMEOUT,
            reason: "out of range",
        });
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MapSettingsSource;
    use axum::Router;
    use axum::extract::{Request, State};
    use axum::http::StatusCode;
    use opentelemetry::metrics::MeterProvider as _;
    use opentelemetry::trace::Tracer;
    use serde_json::Value;
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Instant;
    use tracing_subscriber::Registry;

    #[derive(Clone)]
    struct BufferWriter(Arc<Mutex<Vec<u8>>>);

    impl Write for BufferWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("buffer lock").extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for BufferWriter {
        type Writer = Self;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn from_source_uses_local_collector_defaults() {
        let settings = TelemetrySettings::from_source(&MapSettingsSource::new()).expect("defaults");
        assert_eq!(settings.otlp_endpoint.scheme(), "http");
        assert_eq!(settings.otlp_endpoint.host_str(), Some("127.0.0.1"));
        assert_eq!(settings.otlp_endpoint.port(), Some(4318));
        assert_eq!(settings.service_name, DEFAULT_OTEL_SERVICE_NAME);
        assert_eq!(
            settings.export_timeout,
            Duration::from_secs(DEFAULT_OTEL_EXPORT_TIMEOUT_SECS)
        );
    }

    #[test]
    fn from_source_accepts_explicit_http_collector() {
        let source = MapSettingsSource::new()
            .with(KEY_OTLP_ENDPOINT, "http://otel-collector:4318")
            .with(KEY_SERVICE_NAME, "lewo-api")
            .with(KEY_EXPORT_TIMEOUT, "10");
        let settings = TelemetrySettings::from_source(&source).expect("explicit");
        assert_eq!(
            settings.otlp_endpoint.as_str(),
            "http://otel-collector:4318/"
        );
        assert_eq!(settings.service_name, "lewo-api");
        assert_eq!(settings.export_timeout, Duration::from_secs(10));
    }

    #[test]
    fn from_source_rejects_userinfo_in_endpoint() {
        let source =
            MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://user:secret@127.0.0.1:4318");
        let error = TelemetrySettings::from_source(&source).expect_err("userinfo");
        assert_eq!(
            error,
            TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "userinfo is not allowed",
            }
        );
        assert!(!format!("{error:?}").contains("secret"));
        assert!(!error.to_string().contains("secret"));
    }

    #[test]
    fn from_source_rejects_empty_and_control_endpoint() {
        let empty = MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "   ");
        assert!(matches!(
            TelemetrySettings::from_source(&empty),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "must not be empty",
            })
        ));
        let control =
            MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:4318/\u{0007}");
        assert!(matches!(
            TelemetrySettings::from_source(&control),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "contains control characters",
            })
        ));
    }

    #[test]
    fn from_source_rejects_non_http_schemes_and_query() {
        let ftp = MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "ftp://127.0.0.1:4318");
        assert!(matches!(
            TelemetrySettings::from_source(&ftp),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "must use http or https",
            })
        ));
        let query = MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:4318?x=1");
        assert!(matches!(
            TelemetrySettings::from_source(&query),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "query is not allowed",
            })
        ));
    }

    #[test]
    fn from_source_rejects_signal_paths_as_collector_base() {
        let traces =
            MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:4318/v1/traces");
        assert!(matches!(
            TelemetrySettings::from_source(&traces),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "must be a collector base URL",
            })
        ));
        let metrics =
            MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:4318/v1/metrics");
        assert!(matches!(
            TelemetrySettings::from_source(&metrics),
            Err(TelemetryError::Invalid {
                setting: KEY_OTLP_ENDPOINT,
                reason: "must be a collector base URL",
            })
        ));
    }

    #[test]
    fn derived_otlp_http_endpoints_use_signal_paths() {
        let settings = TelemetrySettings::from_source(&MapSettingsSource::new()).expect("defaults");
        let traces = otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_TRACES_PATH);
        let metrics = otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_METRICS_PATH);
        assert_eq!(traces.scheme(), "http");
        assert_eq!(traces.host_str(), Some("127.0.0.1"));
        assert_eq!(traces.port(), Some(4318));
        assert_eq!(traces.path(), OTLP_HTTP_TRACES_PATH);
        assert_eq!(metrics.path(), OTLP_HTTP_METRICS_PATH);
        assert_ne!(traces.as_str(), settings.otlp_endpoint.as_str());
        assert_ne!(metrics.as_str(), settings.otlp_endpoint.as_str());
        assert_ne!(traces.path(), metrics.path());
    }

    #[test]
    fn from_source_rejects_invalid_service_name_and_timeout() {
        let name = MapSettingsSource::new().with(KEY_SERVICE_NAME, "bad name");
        assert!(matches!(
            TelemetrySettings::from_source(&name),
            Err(TelemetryError::Invalid {
                setting: KEY_SERVICE_NAME,
                reason: "invalid service name",
            })
        ));
        let timeout = MapSettingsSource::new().with(KEY_EXPORT_TIMEOUT, "0");
        assert!(matches!(
            TelemetrySettings::from_source(&timeout),
            Err(TelemetryError::Invalid {
                setting: KEY_EXPORT_TIMEOUT,
                reason: "out of range",
            })
        ));
    }

    #[test]
    fn json_logs_are_structured_objects_with_correlation_fields() {
        let buf = BufferWriter(Arc::new(Mutex::new(Vec::new())));
        let subscriber = Registry::default().with(json_layer(buf.clone()));
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!(
                correlation_id = "11111111-1111-1111-1111-111111111111",
                "ready"
            );
        });
        let bytes = buf.0.lock().expect("buffer lock").clone();
        let line = String::from_utf8(bytes).expect("utf8");
        let parsed: Value = serde_json::from_str(line.trim()).expect("json");
        assert_eq!(parsed["level"], "INFO");
        assert_eq!(parsed["fields"]["message"], "ready");
        assert_eq!(
            parsed["fields"]["correlation_id"],
            "11111111-1111-1111-1111-111111111111"
        );
        assert!(
            parsed.get("span").is_some()
                || parsed.get("spans").is_some()
                || parsed.get("fields").is_some()
        );
    }

    #[test]
    fn json_log_layer_does_not_emit_otlp_log_exporter_types() {
        let production = include_str!("telemetry.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(
            !production.contains(concat!("Log", "Exporter")),
            "JSON stdout is the log transport; OTEL log exporters are out of scope"
        );
        assert!(!production.contains(concat!("opentelemetry", "_appender")));
        assert!(!production.contains(concat!("opentelemetry", "-appender")));
        assert!(production.contains("SpanExporter"));
        assert!(production.contains("MetricExporter"));
        assert!(production.contains(".json()"));
    }

    #[test]
    fn build_succeeds_without_a_live_collector_and_shutdown_is_non_failing() {
        let settings = TelemetrySettings::from_source(
            &MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:1"),
        )
        .expect("settings");
        let runtime = TelemetryRuntime::build(&settings).expect("build");
        let debug = format!("{runtime:?}");
        assert!(debug.contains("TelemetryRuntime"));
        assert!(!debug.contains("secret"));
        runtime.flush();
        runtime.shutdown();
    }

    #[test]
    fn otlp_export_failure_does_not_fail_the_caller() {
        let settings = TelemetrySettings::from_source(
            &MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:1"),
        )
        .expect("settings");
        let runtime = TelemetryRuntime::build(&settings).expect("build");
        let tracer = runtime
            .tracer_provider()
            .tracer(settings.service_name.clone());
        let subscriber =
            Registry::default().with(tracing_opentelemetry::layer().with_tracer(tracer));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("telemetry_probe");
            let _guard = span.enter();
            tracing::info!("probe");
        });
        runtime.shutdown();
    }

    #[test]
    fn settings_debug_does_not_print_map_source_values() {
        let source = MapSettingsSource::new().with(KEY_OTLP_ENDPOINT, "http://127.0.0.1:4318");
        let rendered = format!("{source:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("127.0.0.1"));
    }

    #[test]
    fn otlp_http_exporters_post_to_signal_specific_paths() {
        let (addr_tx, addr_rx) = std::sync::mpsc::channel();
        let (path_tx, path_rx) = std::sync::mpsc::channel();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server = thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("receiver runtime");
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("bind receiver");
                let addr = listener.local_addr().expect("receiver addr");
                addr_tx.send(addr).expect("send addr");
                let app = Router::new()
                    .fallback(capture_otlp_path)
                    .with_state(PathSink(path_tx));
                axum::serve(listener, app)
                    .with_graceful_shutdown(async {
                        let _ = shutdown_rx.await;
                    })
                    .await
                    .expect("receiver serve");
            });
        });
        let addr = addr_rx.recv().expect("receiver addr");

        let settings = TelemetrySettings::from_source(
            &MapSettingsSource::new()
                .with(KEY_OTLP_ENDPOINT, format!("http://{addr}"))
                .with(KEY_EXPORT_TIMEOUT, "2"),
        )
        .expect("settings");
        assert_eq!(settings.otlp_endpoint.path(), "/");
        assert_eq!(
            otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_TRACES_PATH).path(),
            OTLP_HTTP_TRACES_PATH
        );
        assert_eq!(
            otlp_http_signal_url(&settings.otlp_endpoint, OTLP_HTTP_METRICS_PATH).path(),
            OTLP_HTTP_METRICS_PATH
        );

        let runtime = TelemetryRuntime::build(&settings).expect("build");
        let tracer = runtime
            .tracer_provider()
            .tracer(settings.service_name.clone());
        let subscriber =
            Registry::default().with(tracing_opentelemetry::layer().with_tracer(tracer.clone()));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!("telemetry_path_probe");
            let _guard = span.enter();
            tracing::info!("probe");
        });
        tracer.in_span("telemetry_path_probe_sdk", |_| {});
        let meter = runtime.meter_provider().meter("telemetry_path_probe");
        meter
            .u64_counter("telemetry_path_probe_exports")
            .build()
            .add(1, &[]);
        runtime.shutdown();

        let mut paths = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match path_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(path) => {
                    paths.push(path);
                    if paths.iter().any(|path| path == OTLP_HTTP_TRACES_PATH)
                        && paths.iter().any(|path| path == OTLP_HTTP_METRICS_PATH)
                    {
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = shutdown_tx.send(());
        let _ = server.join();

        assert!(
            paths.iter().any(|path| path == OTLP_HTTP_TRACES_PATH),
            "trace exporter must POST to {OTLP_HTTP_TRACES_PATH}, got {paths:?}"
        );
        assert!(
            paths.iter().any(|path| path == OTLP_HTTP_METRICS_PATH),
            "metric exporter must POST to {OTLP_HTTP_METRICS_PATH}, got {paths:?}"
        );
        assert!(
            paths.iter().all(|path| path != "/"),
            "exporters must not POST to the collector root, got {paths:?}"
        );
    }

    #[derive(Clone)]
    struct PathSink(std::sync::mpsc::Sender<String>);

    async fn capture_otlp_path(State(sink): State<PathSink>, request: Request) -> StatusCode {
        let _ = sink.0.send(request.uri().path().to_owned());
        StatusCode::OK
    }
}
