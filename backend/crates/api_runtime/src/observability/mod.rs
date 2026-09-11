//! Observability composition namespace (T038, T272).
//!
//! JSON stdout tracing and OTLP traces/metrics pipeline setup live in [`telemetry`].
//! Bounded product-signal instrumentation remains a later task.

pub mod telemetry;

pub use telemetry::{
    DEFAULT_OTEL_EXPORT_TIMEOUT_SECS, DEFAULT_OTEL_SERVICE_NAME, DEFAULT_OTLP_ENDPOINT,
    TelemetryError, TelemetryRuntime, TelemetrySettings,
};
