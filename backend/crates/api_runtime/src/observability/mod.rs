//! Observability composition namespace (T038, T272, T273).
//!
//! JSON stdout tracing and OTLP traces/metrics pipeline setup live in [`telemetry`].
//! Bounded product-signal instrumentation lives in [`signals`].

pub mod signals;
pub mod telemetry;

pub use signals::{
    ALLOWED_METRIC_LABEL_KEYS, FORBIDDEN_METRIC_LABEL_KEYS, HttpResultClass, ObservabilitySignals,
    OperationClass, SIGNALS_METER_NAME, instrument_http, is_forbidden_metric_label,
};
pub use telemetry::{
    DEFAULT_OTEL_EXPORT_TIMEOUT_SECS, DEFAULT_OTEL_SERVICE_NAME, DEFAULT_OTLP_ENDPOINT,
    TelemetryError, TelemetryRuntime, TelemetrySettings,
};
