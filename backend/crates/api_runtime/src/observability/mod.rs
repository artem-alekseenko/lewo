//! Observability composition namespace (T038, T272, T273, T282).
//!
//! JSON stdout tracing and OTLP traces/metrics pipeline setup live in [`telemetry`].
//! Bounded product-signal instrumentation lives in [`signals`].
//! FR-OBS-004 / CL-002 alert-threshold hooks live in [`alert_thresholds`] and are
//! invoked from [`signals`] when bounded outcomes are recorded.

pub mod alert_thresholds;
pub mod signals;
pub mod telemetry;

pub use alert_thresholds::{
    CONSECUTIVE_SYNC_ALERT_RESULT_CODE, CONSECUTIVE_SYNC_FAILURE_THRESHOLD,
    FALLBACK_ERROR_MIN_ATTEMPTS, FALLBACK_ERROR_RATE_PERCENT_THRESHOLD, FALLBACK_ERROR_WINDOW,
    FALLBACK_RATE_ALERT_RESULT_CODE, FaultAlertKind, FaultAlertMonitor, FaultOutcomeSample,
    KNOWLEDGE_QUOTA_RATIO_ALERT_RESULT_CODE, KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD,
    NO_ACTIVE_SOURCE_VERSION_ALERT_RESULT_CODE, QuotaRatioAlertMonitor,
    SYNCHRONIZATION_FAILURE_RESULT_CODE, consecutive_sync_failures_alert,
    fallback_or_error_rate_alert, is_fallback_or_error, no_active_source_version_alert,
};
pub use signals::{
    ALLOWED_METRIC_LABEL_KEYS, FORBIDDEN_METRIC_LABEL_KEYS, HttpResultClass,
    KNOWN_KNOWLEDGE_SOURCE_LABELS, KnowledgeSourceCallOutcome, ObservabilitySignals,
    OperationClass, SIGNALS_METER_NAME, VocabularyOperation, instrument_http,
    is_forbidden_metric_label, knowledge_lookup_result, knowledge_source_label,
    quota_period_duration,
};
pub use telemetry::{
    DEFAULT_OTEL_EXPORT_TIMEOUT_SECS, DEFAULT_OTEL_SERVICE_NAME, DEFAULT_OTLP_ENDPOINT,
    TelemetryError, TelemetryRuntime, TelemetrySettings,
};
