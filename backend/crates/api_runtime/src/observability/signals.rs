//! Bounded product metrics, logs, and traces (T273, FR-OBS-002/003, ADR-0006).
//!
//! Metrics use an allowlisted label set. User, subject, event, operation, session,
//! assignment, correlation, and trace identifiers never become metric labels; they
//! may appear only on access-controlled logs and traces. Export uses the process
//! meter provider installed by [`super::telemetry`] and never fails a product path.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use axum::extract::Request;
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use identity_access::application::ports::IdentityResolutionApplicationError;
use language_profile::application::{
    MutateLanguageProfileError, MutateLanguageProfileResult, ProfileMutationRejection,
    ReadLanguageProfileError,
};
use onboarding::application::ports::LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION;
use onboarding::application::{
    ClientPlatform, CountedExposureOutcomeKind, ExperimentDecision, IngestOnboardingEventError,
    IngestOnboardingEventOutcome, IngestedOnboardingEventBody,
};
use onboarding::domain::screen_document::{
    AssignedExperimentVariant, ExperimentDelivery, GuidedWithoutAssignmentReason,
};
use opentelemetry::KeyValue;
use opentelemetry::metrics::{Counter, Gauge, Histogram, Meter};
use tracing::Instrument;

use account_policy::interface::{PolicySyncSignal, PolicyTelemetrySink};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::domain::provenance::SourceId;
use knowledge::interface::{LookupTelemetry, QuotaPeriod, SourceCallOutcome};

use super::alert_thresholds::{
    FaultAlertKind, FaultAlertMonitor, QuotaRatioAlertMonitor, no_active_source_version_alert,
};
use crate::composition::resolve_onboarding_screen::ResolveOnboardingScreenError;
use crate::http::error_envelope::RequestCorrelationId;
use crate::http::routes::vocabulary::{
    VOCABULARY_DATA_SOURCES_PATH, VOCABULARY_ENTRIES_PATH, VOCABULARY_ENTRY_PATH,
    VOCABULARY_LOOKUPS_PATH, VOCABULARY_SELECTIONS_PATH,
};
use crate::workers::{
    ExperimentAnalysisWorkerSignal, ExperimentAnalysisWorkerSignals, OutboxWorkerSignal,
    OutboxWorkerSignals, RetentionCleanupModule, RetentionClosedReason, RetentionWorkerSignal,
    RetentionWorkerSignals,
};

/// OpenTelemetry meter name for product signals.
pub const SIGNALS_METER_NAME: &str = "api_runtime.signals";

/// Allowlisted metric label keys (spec Observability Requirements / FR-OBS-003).
pub const ALLOWED_METRIC_LABEL_KEYS: &[&str] = &[
    "operation_class",
    "result_code",
    "platform",
    "schema_version",
    "experiment_version",
    "variant",
    "fallback",
    "timing_validation",
    "event_delivery_reason",
    "retry_class",
    "outcome",
    "result",
    "source",
];

/// Identifier families that MUST NOT appear as metric labels (FR-OBS-003).
pub const FORBIDDEN_METRIC_LABEL_KEYS: &[&str] = &[
    "user",
    "user_id",
    "product_user_id",
    "subject",
    "event",
    "event_id",
    "operation",
    "operation_id",
    "session",
    "session_id",
    "assignment",
    "assignment_id",
    "correlation",
    "correlation_id",
    "trace",
    "trace_id",
];

const CLOSED_EXPERIMENT_VERSION: &str = "1";
const CLOSED_SCHEMA_V1: &str = "1";
const CLOSED_SCHEMA_V2: &str = "2";
const CLOSED_SCHEMA_UNSUPPORTED: &str = "unsupported";

/// Closed HTTP / product operation classes used as metric labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationClass {
    Authentication,
    IdentityResolution,
    LanguageProfileRead,
    LanguageProfileMutate,
    ScreenResolve,
    OnboardingEvent,
    OutboxWorker,
    RetentionWorker,
    ExperimentAnalysis,
    ProcessShutdown,
    HealthLive,
    HealthReady,
    AccountPolicySync,
    Other,
}

impl OperationClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Authentication => "authentication",
            Self::IdentityResolution => "identity_resolution",
            Self::LanguageProfileRead => "language_profile_read",
            Self::LanguageProfileMutate => "language_profile_mutate",
            Self::ScreenResolve => "screen_resolve",
            Self::OnboardingEvent => "onboarding_event",
            Self::OutboxWorker => "outbox_worker",
            Self::RetentionWorker => "retention_worker",
            Self::ExperimentAnalysis => "experiment_analysis",
            Self::ProcessShutdown => "process_shutdown",
            Self::HealthLive => "health_live",
            Self::HealthReady => "health_ready",
            Self::AccountPolicySync => "account_policy_sync",
            Self::Other => "other",
        }
    }

    #[must_use]
    pub fn from_http(method: &Method, path: &str) -> Self {
        match (method, path) {
            (&Method::GET, "/api/v1/language-profile") => Self::LanguageProfileRead,
            (&Method::POST, "/api/v1/language-profile/mutations") => Self::LanguageProfileMutate,
            (&Method::POST, "/api/v1/onboarding/screen-documents:resolve") => Self::ScreenResolve,
            (&Method::POST, "/api/v1/onboarding/events") => Self::OnboardingEvent,
            (&Method::GET, "/live") => Self::HealthLive,
            (&Method::GET, "/ready") => Self::HealthReady,
            (&Method::GET | &Method::POST, "/api/v1/account-policy")
            | (&Method::POST, "/api/v1/account-policy/sync")
            | (&Method::POST, "/api/v1/account-policy/accept")
            | (&Method::POST, "/api/v1/account-policy/choices")
            | (&Method::POST, "/api/v1/account-policy/withdraw") => Self::AccountPolicySync,
            _ => Self::Other,
        }
    }
}

/// Closed HTTP status families (never a raw status number).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpResultClass {
    Ok,
    ClientError,
    ServerError,
}

impl HttpResultClass {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::ClientError => "client_error",
            Self::ServerError => "server_error",
        }
    }

    #[must_use]
    pub fn from_status(status: StatusCode) -> Self {
        if status.is_success() {
            Self::Ok
        } else if status.is_server_error() {
            Self::ServerError
        } else {
            Self::ClientError
        }
    }
}

/// Closed vocabulary operations (018 spec `operation`, label key `operation_class`;
/// the bare `operation` key is a forbidden identifier family under FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VocabularyOperation {
    Lookup,
    CreateEntry,
    ListEntries,
    GetEntry,
    DeleteEntry,
    ConfirmSense,
    ListDataSources,
}

impl VocabularyOperation {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lookup => "vocabulary_lookup",
            Self::CreateEntry => "vocabulary_create_entry",
            Self::ListEntries => "vocabulary_list_entries",
            Self::GetEntry => "vocabulary_get_entry",
            Self::DeleteEntry => "vocabulary_delete_entry",
            Self::ConfirmSense => "vocabulary_confirm_sense",
            Self::ListDataSources => "vocabulary_list_data_sources",
        }
    }

    /// Route template written to the request log; never the entry id.
    #[must_use]
    pub const fn route(self) -> &'static str {
        match self {
            Self::Lookup => VOCABULARY_LOOKUPS_PATH,
            Self::CreateEntry | Self::ListEntries => VOCABULARY_ENTRIES_PATH,
            Self::GetEntry | Self::DeleteEntry => VOCABULARY_ENTRY_PATH,
            Self::ConfirmSense => VOCABULARY_SELECTIONS_PATH,
            Self::ListDataSources => VOCABULARY_DATA_SOURCES_PATH,
        }
    }
}

/// Closed outcomes of one knowledge source call (018 spec Required Outcomes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnowledgeSourceCallOutcome {
    Answered,
    Unavailable,
    NoActiveVersion,
    QuotaExceeded,
    SkippedByQuota,
    TimedOut,
}

impl KnowledgeSourceCallOutcome {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Unavailable => "unavailable",
            Self::NoActiveVersion => "no_active_version",
            Self::QuotaExceeded => "quota_exceeded",
            Self::SkippedByQuota => "quota_skipped",
            Self::TimedOut => "timeout",
        }
    }

    const fn from_lookup(outcome: SourceCallOutcome) -> Self {
        match outcome {
            SourceCallOutcome::Answered => Self::Answered,
            SourceCallOutcome::Unavailable => Self::Unavailable,
            SourceCallOutcome::NoActiveVersion => Self::NoActiveVersion,
            SourceCallOutcome::QuotaExceeded => Self::QuotaExceeded,
            SourceCallOutcome::SkippedByQuota => Self::SkippedByQuota,
            SourceCallOutcome::TimedOut => Self::TimedOut,
        }
    }
}

/// Length of one quota period for the whole-period quota alert. A calendar month
/// counts as its longest length, so the alert never fires before a whole month.
#[must_use]
pub const fn quota_period_duration(period: QuotaPeriod) -> Duration {
    match period {
        QuotaPeriod::HourlyUtc => Duration::from_secs(60 * 60),
        QuotaPeriod::DailyUtc => Duration::from_secs(24 * 60 * 60),
        QuotaPeriod::CalendarMonthUtc => Duration::from_secs(31 * 24 * 60 * 60),
    }
}

/// Knowledge source ids that keep their own `source` label value; others are `other`.
pub const KNOWN_KNOWLEDGE_SOURCE_LABELS: &[&str] = &["wiktionary-en-wiktextract"];

/// Bounded `source` label value of a knowledge source id.
#[must_use]
pub fn knowledge_source_label(source_id: &str) -> &'static str {
    KNOWN_KNOWLEDGE_SOURCE_LABELS
        .iter()
        .copied()
        .find(|known| *known == source_id)
        .unwrap_or("other")
}

/// Spec `knowledge_lookup_total{result=hit|partial|miss|source_unavailable}` value.
#[must_use]
pub const fn knowledge_lookup_result(outcome: LookupOutcome) -> &'static str {
    match outcome {
        LookupOutcome::Found => "hit",
        LookupOutcome::Partial => "partial",
        LookupOutcome::NotFound => "miss",
        LookupOutcome::SourceUnavailable => "source_unavailable",
    }
}

/// Histogram bucket bounds in seconds. The SDK defaults assume milliseconds and
/// would put every request into the first bucket.
const DURATION_BUCKETS_SECONDS: [f64; 12] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.0, 3.0, 5.0, 10.0,
];

/// Process-wide bounded product signals.
#[derive(Clone)]
pub struct ObservabilitySignals {
    vocabulary_requests: Counter<u64>,
    vocabulary_request_duration: Histogram<f64>,
    knowledge_lookups: Counter<u64>,
    knowledge_source_calls: Counter<u64>,
    knowledge_quota_used_ratio: Gauge<f64>,
    quota_ratio_alert_monitor: Arc<QuotaRatioAlertMonitor>,
    /// Set while the no-active-source-version alert has fired and no source answered.
    no_active_version_alerted: Arc<AtomicBool>,
    requests: Counter<u64>,
    request_duration: Histogram<f64>,
    policy_sync_duration: Histogram<f64>,
    outcomes: Counter<u64>,
    worker_backlog: Gauge<u64>,
    alert_monitor: Arc<FaultAlertMonitor>,
    /// Account-policy sync streak and 24-hour rate. Kept off `alert_monitor` so
    /// policy samples cannot reset or extend the onboarding consecutive-sync
    /// streak, and cannot enter the existing fallback/error rate denominator.
    account_policy_alert_monitor: Arc<FaultAlertMonitor>,
}

impl std::fmt::Debug for ObservabilitySignals {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ObservabilitySignals")
            .field("meter", &SIGNALS_METER_NAME)
            .finish()
    }
}

impl ObservabilitySignals {
    /// Build instruments against an explicit meter (tests and composition).
    #[must_use]
    pub fn from_meter(meter: Meter) -> Self {
        Self {
            vocabulary_requests: meter
                .u64_counter("vocabulary_requests_total")
                .with_description("Vocabulary requests by closed operation and outcome")
                .build(),
            vocabulary_request_duration: meter
                .f64_histogram("vocabulary_request_duration_seconds")
                .with_description("Vocabulary request duration in seconds")
                .with_boundaries(DURATION_BUCKETS_SECONDS.to_vec())
                .build(),
            knowledge_lookups: meter
                .u64_counter("knowledge_lookup_total")
                .with_description("Knowledge lookups by hit, partial, miss or source_unavailable")
                .build(),
            knowledge_source_calls: meter
                .u64_counter("knowledge_source_calls_total")
                .with_description("Knowledge source calls by bounded source and outcome")
                .build(),
            knowledge_quota_used_ratio: meter
                .f64_gauge("knowledge_quota_used_ratio")
                .with_description("Used share of a knowledge source free quota")
                .build(),
            quota_ratio_alert_monitor: Arc::new(QuotaRatioAlertMonitor::new()),
            no_active_version_alerted: Arc::new(AtomicBool::new(false)),
            requests: meter
                .u64_counter("lewo.http.requests")
                .with_description("HTTP requests by closed operation class and result class")
                .build(),
            request_duration: meter
                .f64_histogram("lewo.http.request.duration_seconds")
                .with_description("HTTP request duration in seconds")
                .with_boundaries(DURATION_BUCKETS_SECONDS.to_vec())
                .build(),
            policy_sync_duration: meter
                .f64_histogram("lewo.account_policy.sync.duration_seconds")
                .with_description("Account-policy sync latency in seconds")
                .with_boundaries(DURATION_BUCKETS_SECONDS.to_vec())
                .build(),
            outcomes: meter
                .u64_counter("lewo.product.outcomes")
                .with_description("Bounded product outcomes listed in FR-OBS-002")
                .build(),
            worker_backlog: meter
                .u64_gauge("lewo.worker.backlog")
                .with_description("Worker backlog counts by closed result code")
                .build(),
            alert_monitor: Arc::new(FaultAlertMonitor::new()),
            account_policy_alert_monitor: Arc::new(FaultAlertMonitor::new()),
        }
    }

    /// Instruments bound to the process meter with a dedicated FR-OBS-004 monitor.
    #[must_use]
    pub fn from_process_meter() -> Self {
        Self::from_meter(opentelemetry::global::meter(SIGNALS_METER_NAME))
    }

    /// Instruments bound to the process global meter provider.
    #[must_use]
    pub fn process() -> &'static Self {
        static SIGNALS: OnceLock<ObservabilitySignals> = OnceLock::new();
        SIGNALS.get_or_init(Self::from_process_meter)
    }

    /// Rolling FR-OBS-004 monitoring configuration attached to this signal set.
    #[must_use]
    pub fn fault_alert_monitor(&self) -> &FaultAlertMonitor {
        &self.alert_monitor
    }

    /// Account-policy consecutive-sync and failure-rate monitor.
    ///
    /// Uses the same five-consecutive and >5%/20/24h thresholds as
    /// [`Self::fault_alert_monitor`], over account-policy sync attempts only.
    #[must_use]
    pub fn account_policy_alert_monitor(&self) -> &FaultAlertMonitor {
        &self.account_policy_alert_monitor
    }

    /// Observe a historical bounded outcome for the 24-hour fallback/error window.
    pub fn record_fault_outcome_at(&self, result_code: &'static str, recorded_at: SystemTime) {
        self.dispatch_fault_observation(result_code, recorded_at, false);
    }

    /// HTTP latency and error-rate signal. Labels are closed classes only.
    pub fn record_http(
        &self,
        operation_class: OperationClass,
        result_class: HttpResultClass,
        duration: Duration,
        correlation_id: Option<&str>,
    ) {
        let labels = [
            label("operation_class", operation_class.as_str()),
            label("result_code", result_class.as_str()),
        ];
        self.requests.add(1, &labels);
        self.request_duration
            .record(duration.as_secs_f64(), &labels);
        tracing::info!(
            operation_class = operation_class.as_str(),
            result_code = result_class.as_str(),
            correlation_id = correlation_id.unwrap_or(""),
            "http.request.completed"
        );
        // Account-policy failures have their own monitor and stay out of this rate.
        if result_class == HttpResultClass::ServerError
            && operation_class != OperationClass::AccountPolicySync
        {
            self.dispatch_fault_observation(result_class.as_str(), SystemTime::now(), false);
        }
    }

    /// One vocabulary request: metrics plus one structured log with route, outcome
    /// code, latency, source outcome and correlation id. Typed forms are never
    /// passed here, so they cannot reach logs or metrics (018 spec).
    pub fn record_vocabulary_request(
        &self,
        operation: VocabularyOperation,
        outcome: &'static str,
        lookup: Option<LookupOutcome>,
        duration: Duration,
        correlation_id: &str,
    ) {
        let operation_class = operation.as_str();
        self.vocabulary_requests.add(
            1,
            &[
                label("operation_class", operation_class),
                label("outcome", outcome),
            ],
        );
        self.vocabulary_request_duration.record(
            duration.as_secs_f64(),
            &[label("operation_class", operation_class)],
        );
        let source_outcome = lookup.map_or("none", knowledge_lookup_result);
        if let Some(lookup) = lookup {
            self.knowledge_lookups
                .add(1, &[label("result", knowledge_lookup_result(lookup))]);
        }
        tracing::info!(
            route = operation.route(),
            operation_class,
            outcome,
            latency_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX),
            source_outcome,
            correlation_id,
            "vocabulary.request"
        );
    }

    /// One knowledge source call or quota skip with a bounded source label.
    pub fn record_knowledge_source_call(
        &self,
        source_id: &str,
        outcome: KnowledgeSourceCallOutcome,
    ) {
        let source = knowledge_source_label(source_id);
        self.knowledge_source_calls.add(
            1,
            &[label("source", source), label("outcome", outcome.as_str())],
        );
    }

    /// Current quota used ratio of a source; evaluates the whole-period alert.
    ///
    /// Returns the alert when the ratio stayed at or above 0.9 for `period`.
    pub fn record_knowledge_quota_used_ratio(
        &self,
        source_id: &str,
        ratio: f64,
        period: Duration,
        at: SystemTime,
    ) -> Option<FaultAlertKind> {
        let source = knowledge_source_label(source_id);
        self.knowledge_quota_used_ratio
            .record(ratio, &[label("source", source)]);
        self.quota_ratio_alert_monitor
            .observe(source, ratio, period, at)
            .then(|| self.emit_fault_alert(FaultAlertKind::KnowledgeQuotaRatio))
    }

    /// Number of active knowledge source versions; alerts when none is active.
    ///
    /// The alert fires once until an active version is observed again.
    pub fn record_knowledge_active_source_versions(
        &self,
        active_versions: usize,
    ) -> Option<FaultAlertKind> {
        if !no_active_source_version_alert(active_versions) {
            self.no_active_version_alerted
                .store(false, Ordering::Relaxed);
            return None;
        }
        (!self.no_active_version_alerted.swap(true, Ordering::Relaxed))
            .then(|| self.emit_fault_alert(FaultAlertKind::NoActiveSourceVersion))
    }

    /// Bounded account-policy outcome, retry class, and latency.
    ///
    /// Labels stay on the allowlist. Alerts reuse the five-consecutive threshold
    /// and the rate above 5% across at least 20 attempts in 24 hours, evaluated
    /// only on [`Self::account_policy_alert_monitor`]. Correlation stays on the
    /// active trace span and is never a metric label.
    pub fn record_account_policy_sync(&self, signal: PolicySyncSignal) {
        let operation_class = OperationClass::AccountPolicySync.as_str();
        let result_code = signal.outcome().as_str();
        let retry_class = signal.retry_class().as_str();
        let outcome_labels = [
            label("operation_class", operation_class),
            label("result_code", result_code),
            label("retry_class", retry_class),
        ];
        self.outcomes.add(1, &outcome_labels);
        let latency_labels = [
            label("operation_class", operation_class),
            label("result_code", result_code),
        ];
        self.policy_sync_duration
            .record(signal.latency().as_secs_f64(), &latency_labels);
        let span = tracing::info_span!(
            "account_policy.sync",
            operation_class,
            result_code,
            retry_class,
        );
        span.in_scope(|| {
            tracing::info!(
                operation_class,
                result_code,
                retry_class,
                "account_policy.sync"
            );
        });
        self.dispatch_account_policy_observation(
            signal.outcome().alert_result_code(),
            SystemTime::now(),
        );
    }

    pub fn record_authentication(&self, result_code: &'static str, correlation_id: &str) {
        self.record_outcome(
            OperationClass::Authentication,
            result_code,
            &[],
            correlation_id,
            "authentication.decision",
        );
    }

    pub fn record_identity_resolution(
        &self,
        error: IdentityResolutionApplicationError,
        correlation_id: &str,
    ) {
        self.record_outcome(
            OperationClass::IdentityResolution,
            identity_result_code(error),
            &[],
            correlation_id,
            "identity.resolution",
        );
    }

    pub fn record_authorize_active_user(&self, result_code: &'static str, correlation_id: &str) {
        self.record_outcome(
            OperationClass::IdentityResolution,
            result_code,
            &[],
            correlation_id,
            "identity.authorization",
        );
    }

    pub fn record_profile_read(&self, result_code: &'static str, correlation_id: &str) {
        self.record_outcome(
            OperationClass::LanguageProfileRead,
            result_code,
            &[],
            correlation_id,
            "language_profile.read",
        );
    }

    pub fn record_profile_read_error(
        &self,
        error: &ReadLanguageProfileError,
        correlation_id: &str,
    ) {
        self.record_profile_read(profile_read_result_code(error), correlation_id);
    }

    pub fn record_profile_mutate_success(
        &self,
        result: &MutateLanguageProfileResult,
        correlation_id: &str,
    ) {
        self.record_outcome(
            OperationClass::LanguageProfileMutate,
            profile_mutate_success_code(result),
            &[],
            correlation_id,
            "language_profile.mutate",
        );
    }

    pub fn record_profile_mutate_error(
        &self,
        error: &MutateLanguageProfileError,
        correlation_id: &str,
    ) {
        self.record_outcome(
            OperationClass::LanguageProfileMutate,
            profile_mutate_result_code(error),
            &[],
            correlation_id,
            "language_profile.mutate",
        );
    }

    pub fn record_screen_issued(&self, delivery: ExperimentDelivery, correlation_id: &str) {
        match delivery {
            ExperimentDelivery::Assigned { variant, .. } => {
                let extras = [
                    label("variant", assigned_variant_token(variant)),
                    label("experiment_version", closed_experiment_version()),
                    label("fallback", "none"),
                ];
                self.record_outcome(
                    OperationClass::ScreenResolve,
                    "assigned",
                    &extras,
                    correlation_id,
                    "screen.assignment",
                );
            }
            ExperimentDelivery::GuidedWithoutAssignment { reason } => {
                let extras = [
                    label("fallback", guided_fallback_token(reason)),
                    label("experiment_version", closed_experiment_version()),
                    label("variant", "guided"),
                ];
                self.record_outcome(
                    OperationClass::ScreenResolve,
                    "eligibility_fallback",
                    &extras,
                    correlation_id,
                    "screen.eligibility_fallback",
                );
            }
        }
    }

    pub fn record_screen_compatibility(&self, correlation_id: &str) {
        let extras = [label("fallback", "document_incompatible")];
        self.record_outcome(
            OperationClass::ScreenResolve,
            "compatibility_unavailable",
            &extras,
            correlation_id,
            "screen.compatibility",
        );
    }

    pub fn record_screen_error(&self, error: &ResolveOnboardingScreenError, correlation_id: &str) {
        self.record_outcome(
            OperationClass::ScreenResolve,
            screen_error_result_code(error),
            &[],
            correlation_id,
            "screen.resolve",
        );
    }

    pub fn record_onboarding_event(
        &self,
        body: &IngestedOnboardingEventBody,
        outcome: &IngestOnboardingEventOutcome,
        platform: ClientPlatform,
        schema_version: &str,
        correlation_id: &str,
    ) {
        let schema_version = closed_schema_version(schema_version);
        let platform = platform.as_str();
        let (result_code, extras) =
            onboarding_event_labels(body, outcome, platform, schema_version);
        self.record_outcome(
            OperationClass::OnboardingEvent,
            result_code,
            &extras,
            correlation_id,
            "onboarding.event",
        );
    }

    pub fn record_onboarding_event_error(
        &self,
        error: &IngestOnboardingEventError,
        platform: Option<ClientPlatform>,
        schema_version: Option<&str>,
        correlation_id: &str,
    ) {
        let mut extras = Vec::new();
        if let Some(platform) = platform {
            extras.push(label("platform", platform.as_str()));
        }
        if let Some(schema_version) = schema_version {
            extras.push(label(
                "schema_version",
                closed_schema_version(schema_version),
            ));
        }
        self.record_outcome(
            OperationClass::OnboardingEvent,
            ingest_error_result_code(error),
            &extras,
            correlation_id,
            "onboarding.event",
        );
    }

    pub fn record_graceful_shutdown(&self) {
        self.record_outcome(
            OperationClass::ProcessShutdown,
            "drain_started",
            &[],
            "",
            "process.graceful_shutdown",
        );
    }

    /// Record one derived counted-exposure outcome (FR-OBS-002 abandonment).
    ///
    /// Completions stay `completion_associated` at ingest. Explicit exits stay
    /// `explicit_exit` at ingest. Mature-window abandonment uses a distinct
    /// `derived_abandonment` result code even when an exit supplied a reason.
    pub fn record_derived_counted_outcome(&self, kind: CountedExposureOutcomeKind) {
        if derived_outcome_result_code(kind) != "derived_abandonment" {
            return;
        }
        if let Some(reason) = derived_abandonment_reason(kind) {
            self.record_derived_abandonment(1, reason);
        }
    }

    fn record_derived_outcomes(&self, abandonments: u64, completions: u64) {
        self.record_backlog(
            OperationClass::ExperimentAnalysis,
            "derived_completion",
            completions,
        );
        self.record_derived_abandonment(abandonments, "window_elapsed");
    }

    fn record_derived_abandonment(&self, count: u64, reason: &'static str) {
        self.record_backlog(
            OperationClass::ExperimentAnalysis,
            "derived_abandonment",
            count,
        );
        let labels = [
            label(
                "operation_class",
                OperationClass::ExperimentAnalysis.as_str(),
            ),
            label("result_code", "derived_abandonment"),
        ];
        self.outcomes.add(1, &labels);
        tracing::info!(
            operation_class = OperationClass::ExperimentAnalysis.as_str(),
            result_code = "derived_abandonment",
            abandonment_reason = reason,
            derived_abandonments = count,
            "worker.derived_abandonment"
        );
    }

    /// Records and logs the removed counts of one `knowledge` retention batch (018 spec
    /// Observability).
    fn record_knowledge_retention(&self, lookup_records_deleted: u64, l0_rows_deleted: u64) {
        let operation_class = OperationClass::RetentionWorker;
        self.record_backlog(
            operation_class,
            "knowledge_lookup_records",
            lookup_records_deleted,
        );
        self.record_backlog(operation_class, "knowledge_l0_rows", l0_rows_deleted);
        let labels = [
            label("operation_class", operation_class.as_str()),
            label("result_code", "knowledge_batch"),
        ];
        self.outcomes.add(1, &labels);
        tracing::info!(
            operation_class = operation_class.as_str(),
            result_code = "knowledge_batch",
            lookup_records_deleted,
            l0_rows_deleted,
            "worker.knowledge_retention"
        );
    }

    fn record_outcome(
        &self,
        operation_class: OperationClass,
        result_code: &'static str,
        extras: &[KeyValue],
        correlation_id: &str,
        message: &'static str,
    ) {
        let mut labels = Vec::with_capacity(2 + extras.len());
        labels.push(label("operation_class", operation_class.as_str()));
        labels.push(label("result_code", result_code));
        labels.extend_from_slice(extras);
        debug_assert!(
            labels.iter().all(|kv| ALLOWED_METRIC_LABEL_KEYS
                .iter()
                .any(|allowed| kv.key.as_str() == *allowed)),
            "metric labels must stay on the FR-OBS-003 allowlist"
        );
        self.outcomes.add(1, &labels);
        tracing::info!(
            operation_class = operation_class.as_str(),
            result_code,
            correlation_id,
            "{message}"
        );
        match operation_class {
            OperationClass::OnboardingEvent => {
                self.dispatch_fault_observation(result_code, SystemTime::now(), true);
            }
            OperationClass::ScreenResolve => {
                self.dispatch_fault_observation(result_code, SystemTime::now(), false);
            }
            _ => {}
        }
    }

    fn record_worker_outcome(
        &self,
        operation_class: OperationClass,
        result_code: &'static str,
        extras: &[KeyValue],
    ) {
        let mut labels = Vec::with_capacity(2 + extras.len());
        labels.push(label("operation_class", operation_class.as_str()));
        labels.push(label("result_code", result_code));
        labels.extend_from_slice(extras);
        self.outcomes.add(1, &labels);
        // Idle polls repeat several times per second; the counter already shows them.
        let idle_poll = result_code == "idle"
            || extras.contains(&KeyValue::new("event_delivery_reason", "empty"));
        if idle_poll {
            tracing::debug!(
                operation_class = operation_class.as_str(),
                result_code,
                "worker.outcome"
            );
        } else {
            tracing::info!(
                operation_class = operation_class.as_str(),
                result_code,
                "worker.outcome"
            );
        }
        if result_code == "unavailable" {
            self.dispatch_fault_observation(result_code, SystemTime::now(), false);
        }
    }

    fn dispatch_fault_observation(
        &self,
        result_code: &'static str,
        at: SystemTime,
        include_consecutive_sync: bool,
    ) {
        let fired = if include_consecutive_sync {
            self.alert_monitor.observe(result_code, at)
        } else {
            self.alert_monitor.observe_rate_sample(result_code, at)
        };
        for kind in fired {
            self.emit_fault_alert(kind);
        }
    }

    /// Record one account-policy sample on its own streak and rate window.
    fn dispatch_account_policy_observation(&self, result_code: &'static str, at: SystemTime) {
        let fired = self.account_policy_alert_monitor.observe(result_code, at);
        for kind in fired {
            self.emit_fault_alert(kind);
        }
    }

    fn emit_fault_alert(&self, kind: FaultAlertKind) -> FaultAlertKind {
        let result_code = kind.as_str();
        let labels = [
            label("operation_class", OperationClass::Other.as_str()),
            label("result_code", result_code),
        ];
        self.outcomes.add(1, &labels);
        tracing::warn!(
            operation_class = OperationClass::Other.as_str(),
            result_code,
            "observability.fault_alert"
        );
        kind
    }

    fn record_backlog(
        &self,
        operation_class: OperationClass,
        result_code: &'static str,
        value: u64,
    ) {
        let labels = [
            label("operation_class", operation_class.as_str()),
            label("result_code", result_code),
        ];
        self.worker_backlog.record(value, &labels);
    }
}

impl PolicyTelemetrySink for ObservabilitySignals {
    fn record_policy_sync(&self, signal: PolicySyncSignal) {
        self.record_account_policy_sync(signal);
    }
}

impl OutboxWorkerSignals for ObservabilitySignals {
    fn emit(&self, signal: OutboxWorkerSignal) {
        match signal {
            OutboxWorkerSignal::Backlog {
                eligible_count,
                delayed_count,
                exhausted_count,
            } => {
                self.record_backlog(OperationClass::OutboxWorker, "eligible", eligible_count);
                self.record_backlog(OperationClass::OutboxWorker, "delayed", delayed_count);
                self.record_backlog(OperationClass::OutboxWorker, "exhausted", exhausted_count);
                let extras = [label(
                    "event_delivery_reason",
                    outbox_backlog_reason(eligible_count, delayed_count, exhausted_count),
                )];
                self.record_worker_outcome(OperationClass::OutboxWorker, "backlog", &extras);
            }
            OutboxWorkerSignal::RetryScheduled { .. } => {
                let extras = [label("event_delivery_reason", "retry_scheduled")];
                self.record_worker_outcome(
                    OperationClass::OutboxWorker,
                    "retry_scheduled",
                    &extras,
                );
            }
            OutboxWorkerSignal::RetryExhausted { .. } => {
                let extras = [label("event_delivery_reason", "retry_exhausted")];
                self.record_worker_outcome(
                    OperationClass::OutboxWorker,
                    "retry_exhausted",
                    &extras,
                );
            }
            OutboxWorkerSignal::DeliverySucceeded => {
                let extras = [label("event_delivery_reason", "delivered")];
                self.record_worker_outcome(OperationClass::OutboxWorker, "delivered", &extras);
            }
            OutboxWorkerSignal::ClaimIdle => {
                self.record_worker_outcome(OperationClass::OutboxWorker, "idle", &[]);
            }
            OutboxWorkerSignal::OutboxUnavailable => {
                let extras = [label("event_delivery_reason", "unavailable")];
                self.record_worker_outcome(OperationClass::OutboxWorker, "unavailable", &extras);
            }
            OutboxWorkerSignal::AckPending => {
                let extras = [label("event_delivery_reason", "ack_pending")];
                self.record_worker_outcome(OperationClass::OutboxWorker, "ack_pending", &extras);
            }
        }
    }
}

impl RetentionWorkerSignals for ObservabilitySignals {
    fn emit(&self, signal: RetentionWorkerSignal) {
        match signal {
            RetentionWorkerSignal::Batch {
                identity_tombstones_deleted,
                identity_audits_deleted,
                language_profile_operations_compacted,
                language_profile_audits_deleted,
                onboarding_deleted,
            } => {
                self.record_backlog(
                    OperationClass::RetentionWorker,
                    "identity_tombstones",
                    identity_tombstones_deleted,
                );
                self.record_backlog(
                    OperationClass::RetentionWorker,
                    "identity_audits",
                    identity_audits_deleted,
                );
                self.record_backlog(
                    OperationClass::RetentionWorker,
                    "profile_operations",
                    language_profile_operations_compacted,
                );
                self.record_backlog(
                    OperationClass::RetentionWorker,
                    "profile_audits",
                    language_profile_audits_deleted,
                );
                self.record_backlog(
                    OperationClass::RetentionWorker,
                    "onboarding_deleted",
                    onboarding_deleted,
                );
                self.record_worker_outcome(OperationClass::RetentionWorker, "batch", &[]);
            }
            RetentionWorkerSignal::KnowledgeBatch {
                lookup_records_deleted,
                l0_rows_deleted,
            } => self.record_knowledge_retention(lookup_records_deleted, l0_rows_deleted),
            RetentionWorkerSignal::Idle => {
                self.record_worker_outcome(OperationClass::RetentionWorker, "idle", &[]);
            }
            RetentionWorkerSignal::InvalidBatchLimit => {
                self.record_worker_outcome(
                    OperationClass::RetentionWorker,
                    "invalid_batch_limit",
                    &[],
                );
            }
            RetentionWorkerSignal::ModuleFailed { module, reason } => {
                let extras = [label("fallback", retention_module_token(module))];
                self.record_worker_outcome(
                    OperationClass::RetentionWorker,
                    retention_reason_token(reason),
                    &extras,
                );
            }
        }
    }
}

impl ExperimentAnalysisWorkerSignals for ObservabilitySignals {
    fn emit(&self, signal: ExperimentAnalysisWorkerSignal) {
        match signal {
            ExperimentAnalysisWorkerSignal::Backlog {
                eligible_count,
                delayed_count,
                exhausted_count,
            } => {
                self.record_backlog(
                    OperationClass::ExperimentAnalysis,
                    "eligible",
                    eligible_count,
                );
                self.record_backlog(OperationClass::ExperimentAnalysis, "delayed", delayed_count);
                self.record_backlog(
                    OperationClass::ExperimentAnalysis,
                    "exhausted",
                    exhausted_count,
                );
                self.record_worker_outcome(OperationClass::ExperimentAnalysis, "backlog", &[]);
            }
            ExperimentAnalysisWorkerSignal::WaitingForMatureWindows => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "waiting_for_mature_windows",
                    &[],
                );
            }
            ExperimentAnalysisWorkerSignal::PendingOutboxBacklog => {
                let extras = [label("event_delivery_reason", "pending_outbox_backlog")];
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "pending_outbox_backlog",
                    &extras,
                );
            }
            ExperimentAnalysisWorkerSignal::Persisted { decision } => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    experiment_decision_token(decision),
                    &[label("experiment_version", closed_experiment_version())],
                );
            }
            ExperimentAnalysisWorkerSignal::DerivedOutcomes {
                abandonments,
                completions,
            } => {
                self.record_derived_outcomes(abandonments, completions);
            }
            ExperimentAnalysisWorkerSignal::AlreadyPersisted { decision } => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "already_persisted",
                    &[
                        label("experiment_version", closed_experiment_version()),
                        label("variant", experiment_decision_token(decision)),
                    ],
                );
            }
            ExperimentAnalysisWorkerSignal::SafetyStopInvoked => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "safety_stop_invoked",
                    &[label("experiment_version", closed_experiment_version())],
                );
            }
            ExperimentAnalysisWorkerSignal::OutboxUnavailable => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "outbox_unavailable",
                    &[],
                );
            }
            ExperimentAnalysisWorkerSignal::AnalysisUnavailable => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "analysis_unavailable",
                    &[],
                );
            }
            ExperimentAnalysisWorkerSignal::PersistUnavailable => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "persist_unavailable",
                    &[],
                );
            }
            ExperimentAnalysisWorkerSignal::StopUnavailable => {
                self.record_worker_outcome(
                    OperationClass::ExperimentAnalysis,
                    "stop_unavailable",
                    &[],
                );
            }
        }
    }
}

/// Tower/Axum middleware: request latency, error class, and a correlated span.
pub async fn instrument_http(request: Request, next: Next) -> Response {
    let operation_class = OperationClass::from_http(request.method(), request.uri().path());
    let correlation = request
        .extensions()
        .get::<RequestCorrelationId>()
        .map(RequestCorrelationId::as_str)
        .unwrap_or("")
        .to_owned();
    let span = tracing::info_span!(
        "http.request",
        operation_class = operation_class.as_str(),
        correlation_id = correlation.as_str(),
    );
    let started = Instant::now();
    let response = next.run(request).instrument(span).await;
    ObservabilitySignals::process().record_http(
        operation_class,
        HttpResultClass::from_status(response.status()),
        started.elapsed(),
        Some(correlation.as_str()),
    );
    response
}

/// Knowledge lookup telemetry (018 spec Observability): source calls and quota
/// skips, quota used ratios with the whole-period alert, and the no-active-version
/// alert. An answered call shows an active version; `no_active_version` shows none.
impl LookupTelemetry for ObservabilitySignals {
    fn source_call(&self, source_id: &SourceId, outcome: SourceCallOutcome) {
        self.record_knowledge_source_call(
            source_id.as_str(),
            KnowledgeSourceCallOutcome::from_lookup(outcome),
        );
        match outcome {
            SourceCallOutcome::Answered => {
                self.record_knowledge_active_source_versions(1);
            }
            SourceCallOutcome::NoActiveVersion => {
                self.record_knowledge_active_source_versions(0);
            }
            _ => {}
        }
    }

    fn quota_used_ratio(&self, source_id: &SourceId, ratio: f64, period: QuotaPeriod) {
        self.record_knowledge_quota_used_ratio(
            source_id.as_str(),
            ratio,
            quota_period_duration(period),
            SystemTime::now(),
        );
    }
}

/// True when `key` is a forbidden unbounded identifier family (FR-OBS-003).
#[must_use]
pub fn is_forbidden_metric_label(key: &str) -> bool {
    FORBIDDEN_METRIC_LABEL_KEYS
        .iter()
        .any(|forbidden| key.eq_ignore_ascii_case(forbidden))
}

fn label(key: &'static str, value: &'static str) -> KeyValue {
    assert!(
        ALLOWED_METRIC_LABEL_KEYS.contains(&key),
        "metric label {key} is not allowlisted"
    );
    assert!(
        !is_forbidden_metric_label(key),
        "metric label {key} is forbidden by FR-OBS-003"
    );
    KeyValue::new(key, value)
}

fn closed_experiment_version() -> &'static str {
    debug_assert_eq!(LANGUAGE_PROFILE_ONBOARDING_EXPERIMENT_VERSION, 1);
    CLOSED_EXPERIMENT_VERSION
}

fn closed_schema_version(raw: &str) -> &'static str {
    match raw {
        CLOSED_SCHEMA_V1 => CLOSED_SCHEMA_V1,
        CLOSED_SCHEMA_V2 => CLOSED_SCHEMA_V2,
        _ => CLOSED_SCHEMA_UNSUPPORTED,
    }
}

fn identity_result_code(error: IdentityResolutionApplicationError) -> &'static str {
    match error {
        IdentityResolutionApplicationError::ProductAccessDenied => "identity_not_mappable",
        IdentityResolutionApplicationError::RequiredConsentUnsatisfied => "consent_required",
        IdentityResolutionApplicationError::AccountDisabled => "account_disabled",
        IdentityResolutionApplicationError::AccountDeleted => "account_deleted",
        IdentityResolutionApplicationError::MappingConflict => "mapping_conflict",
        IdentityResolutionApplicationError::EligibilityUnavailable(_) => "eligibility_unavailable",
        IdentityResolutionApplicationError::PolicyDecisionUnavailable
        | IdentityResolutionApplicationError::TombstoneDependencyUnavailable
        | IdentityResolutionApplicationError::MappingStorageUnavailable
        | IdentityResolutionApplicationError::AuditPersistenceUnavailable
        | IdentityResolutionApplicationError::TransactionFinalizationUnavailable
        | IdentityResolutionApplicationError::InvalidInternalState => "identity_unavailable",
    }
}

fn profile_mutate_success_code(result: &MutateLanguageProfileResult) -> &'static str {
    match result {
        MutateLanguageProfileResult::Accepted {
            exact_replay,
            created_first_language_set,
            ..
        } => profile_mutate_success_result_code(*exact_replay, false, *created_first_language_set),
        MutateLanguageProfileResult::Unchanged { exact_replay, .. } => {
            profile_mutate_success_result_code(*exact_replay, true, false)
        }
    }
}

fn profile_mutate_success_result_code(
    exact_replay: bool,
    unchanged: bool,
    created_first: bool,
) -> &'static str {
    match (exact_replay, unchanged, created_first) {
        (true, true, _) => "unchanged_exact_retry",
        (true, false, _) => "accepted_exact_retry",
        (false, true, _) => "unchanged",
        (false, false, true) => "accepted_first",
        (false, false, false) => "accepted",
    }
}

fn derived_outcome_result_code(kind: CountedExposureOutcomeKind) -> &'static str {
    match kind {
        CountedExposureOutcomeKind::Completed => "completion_associated",
        CountedExposureOutcomeKind::Abandoned { .. } => "derived_abandonment",
        CountedExposureOutcomeKind::WindowOpen => "window_open",
    }
}

fn derived_abandonment_reason(kind: CountedExposureOutcomeKind) -> Option<&'static str> {
    match kind {
        CountedExposureOutcomeKind::Abandoned {
            exit_reason: Some(reason),
        } => Some(reason.as_str()),
        CountedExposureOutcomeKind::Abandoned { exit_reason: None } => Some("window_elapsed"),
        CountedExposureOutcomeKind::Completed | CountedExposureOutcomeKind::WindowOpen => None,
    }
}

fn profile_read_result_code(error: &ReadLanguageProfileError) -> &'static str {
    match error {
        ReadLanguageProfileError::ResourceNotFound => "resource_not_found",
        ReadLanguageProfileError::Unavailable
        | ReadLanguageProfileError::CatalogueUnavailable
        | ReadLanguageProfileError::CorruptStoredState => "unavailable",
    }
}

fn profile_mutate_result_code(error: &MutateLanguageProfileError) -> &'static str {
    match error {
        MutateLanguageProfileError::AccountAccessUnavailable => "account_access_unavailable",
        MutateLanguageProfileError::ResourceNotFound => "resource_not_found",
        MutateLanguageProfileError::OperationExpired => "operation_expired",
        MutateLanguageProfileError::OperationIdentifierReused => "operation_identifier_reused",
        MutateLanguageProfileError::LanguageSetVersionConflict { .. } => {
            "language_set_version_conflict"
        }
        MutateLanguageProfileError::ValidationFailed(rejection) => match rejection {
            ProfileMutationRejection::OwnershipDenied => "ownership_denied",
            other => other.as_str(),
        },
        MutateLanguageProfileError::Unavailable
        | MutateLanguageProfileError::CatalogueUnavailable
        | MutateLanguageProfileError::AuditPersistenceUnavailable
        | MutateLanguageProfileError::CorruptStoredState => "unavailable",
    }
}

fn screen_error_result_code(error: &ResolveOnboardingScreenError) -> &'static str {
    match error {
        ResolveOnboardingScreenError::AccountAccessUnavailable => "account_access_unavailable",
        ResolveOnboardingScreenError::OperationIdentifierReused
        | ResolveOnboardingScreenError::AuthorizationOperationReused
        | ResolveOnboardingScreenError::Conflict => "operation_identifier_reused",
        ResolveOnboardingScreenError::ResourceNotFound
        | ResolveOnboardingScreenError::FeatureDisabled
        | ResolveOnboardingScreenError::InvalidCapabilities => "resource_not_found",
        ResolveOnboardingScreenError::FeatureConfigurationUnavailable
        | ResolveOnboardingScreenError::FeatureConfigurationInvalid
        | ResolveOnboardingScreenError::Unavailable
        | ResolveOnboardingScreenError::CatalogueUnavailable
        | ResolveOnboardingScreenError::ProfileUnavailable
        | ResolveOnboardingScreenError::AuthorizationUnavailable => "unavailable",
    }
}

fn ingest_error_result_code(error: &IngestOnboardingEventError) -> &'static str {
    match error {
        IngestOnboardingEventError::AccountAccessUnavailable => "account_access_unavailable",
        IngestOnboardingEventError::EventIdentifierReused { .. } => "event_identifier_reused",
        IngestOnboardingEventError::InvalidInput => "event_payload_invalid",
        IngestOnboardingEventError::Unavailable => "unavailable",
    }
}

fn assigned_variant_token(variant: AssignedExperimentVariant) -> &'static str {
    variant.as_str()
}

fn guided_fallback_token(reason: GuidedWithoutAssignmentReason) -> &'static str {
    reason.as_str()
}

fn experiment_decision_token(decision: ExperimentDecision) -> &'static str {
    decision.as_str()
}

fn retention_module_token(module: RetentionCleanupModule) -> &'static str {
    match module {
        RetentionCleanupModule::Identity => "identity",
        RetentionCleanupModule::LanguageProfile => "language_profile",
        RetentionCleanupModule::Onboarding => "onboarding",
        RetentionCleanupModule::Knowledge => "knowledge",
    }
}

fn retention_reason_token(reason: RetentionClosedReason) -> &'static str {
    match reason {
        RetentionClosedReason::Unavailable => "unavailable",
        RetentionClosedReason::CorruptStoredState => "corrupt_stored_state",
        RetentionClosedReason::InvalidBatchLimit => "invalid_batch_limit",
    }
}

fn outbox_backlog_reason(eligible: u64, delayed: u64, exhausted: u64) -> &'static str {
    if exhausted > 0 {
        "retry_exhausted"
    } else if delayed > 0 {
        "delayed"
    } else if eligible > 0 {
        "eligible"
    } else {
        "empty"
    }
}

fn onboarding_event_labels(
    body: &IngestedOnboardingEventBody,
    outcome: &IngestOnboardingEventOutcome,
    platform: &'static str,
    schema_version: &'static str,
) -> (&'static str, Vec<KeyValue>) {
    let mut extras = vec![
        label("platform", platform),
        label("schema_version", schema_version),
        label("experiment_version", closed_experiment_version()),
    ];
    if let Some(variant) = event_variant(body) {
        extras.push(label("variant", variant));
    }
    let result_code = match body {
        IngestedOnboardingEventBody::OnboardingStarted { .. } => match outcome {
            IngestOnboardingEventOutcome::Recorded { .. } => "started",
            IngestOnboardingEventOutcome::Counted { .. } => "counted",
            IngestOnboardingEventOutcome::DiagnosticOnly { reason, .. } => {
                extras.push(label("timing_validation", reason.as_str()));
                "diagnostic_only"
            }
        },
        IngestedOnboardingEventBody::ExperimentVariantRendered { .. } => match outcome {
            IngestOnboardingEventOutcome::Counted { .. } => "counted_exposure",
            IngestOnboardingEventOutcome::DiagnosticOnly { reason, .. } => {
                extras.push(label("timing_validation", reason.as_str()));
                "diagnostic_exposure"
            }
            IngestOnboardingEventOutcome::Recorded { .. } => "recorded_exposure",
        },
        IngestedOnboardingEventBody::ValidationError { .. } => "validation",
        IngestedOnboardingEventBody::OnboardingCompleted { .. } => "completion_associated",
        IngestedOnboardingEventBody::OnboardingExited { reason, .. } => {
            extras.push(label("fallback", reason.as_str()));
            "explicit_exit"
        }
        IngestedOnboardingEventBody::SafeFallbackRendered { reason, .. } => {
            extras.push(label("fallback", reason.as_str()));
            "document_fallback"
        }
        IngestedOnboardingEventBody::SynchronizationFailed { result_code, .. } => {
            extras.push(label("event_delivery_reason", result_code.as_str()));
            "synchronization_failure"
        }
    };
    (result_code, extras)
}

fn event_variant(body: &IngestedOnboardingEventBody) -> Option<&'static str> {
    let experiment = match body {
        IngestedOnboardingEventBody::OnboardingStarted { experiment, .. } => experiment.as_ref(),
        IngestedOnboardingEventBody::ExperimentVariantRendered { experiment, .. } => {
            Some(experiment)
        }
        IngestedOnboardingEventBody::ValidationError { experiment, .. }
        | IngestedOnboardingEventBody::OnboardingCompleted { experiment, .. }
        | IngestedOnboardingEventBody::OnboardingExited { experiment, .. }
        | IngestedOnboardingEventBody::SafeFallbackRendered { experiment, .. }
        | IngestedOnboardingEventBody::SynchronizationFailed { experiment, .. } => {
            experiment.as_ref()
        }
    };
    experiment.map(|context| context.variant().as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MapSettingsSource;
    use crate::observability::TelemetryRuntime;
    use crate::observability::telemetry::TelemetrySettings;
    use account_policy::application::{Document, PolicyError, PolicyRetryClass, PolicyState};
    use account_policy::interface::{PolicySyncOutcome, PolicyTelemetrySink};
    use axum::Router;
    use axum::body::Body;
    use axum::http::Request as HttpRequest;
    use axum::routing::get;
    use identity_access::application::AuthorizeActiveUserError;
    use onboarding::application::{
        IngestedOnboardingEventId, IngestedOnboardingExitReason, IngestedSynchronizationFailureCode,
    };
    use onboarding::domain::screen_document::OperationId;
    use opentelemetry::metrics::MeterProvider as _;
    use serde_json::Value;
    use shared_kernel::ServerInstant;
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;
    use tracing_subscriber::Registry;
    use tracing_subscriber::layer::SubscriberExt;

    const CORRELATION: &str = "11111111-1111-1111-1111-111111111111";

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

    fn test_signals() -> (TelemetryRuntime, ObservabilitySignals) {
        let settings = TelemetrySettings::from_source(
            &MapSettingsSource::new().with("LEWO_OTEL_OTLP_ENDPOINT", "http://127.0.0.1:1"),
        )
        .expect("settings");
        let runtime = TelemetryRuntime::build(&settings).expect("runtime");
        let meter = runtime.meter_provider().meter("signals_test");
        (runtime, ObservabilitySignals::from_meter(meter))
    }

    #[test]
    fn allowlisted_keys_exclude_forbidden_identifier_families() {
        for key in ALLOWED_METRIC_LABEL_KEYS {
            assert!(
                !is_forbidden_metric_label(key),
                "{key} must not be both allowlisted and forbidden"
            );
        }
        for key in FORBIDDEN_METRIC_LABEL_KEYS {
            assert!(is_forbidden_metric_label(key));
            assert!(!ALLOWED_METRIC_LABEL_KEYS.contains(key));
        }
    }

    #[test]
    #[should_panic(expected = "not allowlisted")]
    fn constructing_a_user_id_metric_label_is_rejected() {
        let _ = label("user_id", "anything");
    }

    #[test]
    #[should_panic(expected = "not allowlisted")]
    fn constructing_a_correlation_id_metric_label_is_rejected() {
        let _ = label("correlation_id", CORRELATION);
    }

    #[test]
    #[should_panic(expected = "not allowlisted")]
    fn constructing_an_assignment_id_metric_label_is_rejected() {
        let _ = label("assignment_id", "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    }

    #[test]
    fn production_source_does_not_pass_forbidden_keys_to_keyvalue() {
        let production = include_str!("signals.rs")
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        for key in FORBIDDEN_METRIC_LABEL_KEYS {
            let needle = format!("\"{key}\"");
            let allowed_as_log_field = matches!(
                *key,
                "correlation_id" | "correlation" | "trace" | "trace_id"
            );
            if allowed_as_log_field {
                assert!(
                    !production.contains(&format!("label(\"{key}\"")),
                    "forbidden metric label constructor for {key}"
                );
                continue;
            }
            assert!(
                !production.contains(&needle) || !production.contains("label(") || {
                    !production.contains(&format!("label(\"{key}\""))
                },
                "production metric labels must not use {key}"
            );
        }
        assert!(!production.contains("label(\"user\""));
        assert!(!production.contains("label(\"subject\""));
        assert!(!production.contains("label(\"event_id\""));
        assert!(!production.contains("label(\"operation_id\""));
        assert!(!production.contains("label(\"session_id\""));
        assert!(!production.contains("label(\"assignment_id\""));
        assert!(!production.contains("label(\"trace_id\""));
        assert!(!production.contains("label(\"product_user_id\""));
    }

    #[test]
    fn identity_mapping_conflict_is_a_closed_result_code() {
        assert_eq!(
            identity_result_code(IdentityResolutionApplicationError::MappingConflict),
            "mapping_conflict"
        );
        assert_eq!(
            identity_result_code(IdentityResolutionApplicationError::ProductAccessDenied),
            "identity_not_mappable"
        );
        let _ = AuthorizeActiveUserError::Disabled;
    }

    #[test]
    fn schema_versions_are_bucketed_to_a_closed_set() {
        assert_eq!(closed_schema_version("1"), "1");
        assert_eq!(closed_schema_version("2"), "2");
        assert_eq!(
            closed_schema_version("client-invented-schema-v99"),
            "unsupported"
        );
    }

    #[test]
    fn http_operation_classes_are_path_bounded() {
        assert_eq!(
            OperationClass::from_http(&Method::GET, "/api/v1/language-profile"),
            OperationClass::LanguageProfileRead
        );
        assert_eq!(
            OperationClass::from_http(&Method::POST, "/api/v1/onboarding/events"),
            OperationClass::OnboardingEvent
        );
        assert_eq!(
            OperationClass::from_http(&Method::GET, "/unknown"),
            OperationClass::Other
        );
        assert_eq!(
            OperationClass::from_http(&Method::POST, "/api/v1/account-policy/sync"),
            OperationClass::AccountPolicySync
        );
        assert_eq!(
            OperationClass::from_http(&Method::POST, "/api/v1/account-policy/accept"),
            OperationClass::AccountPolicySync
        );
        assert_eq!(
            OperationClass::from_http(&Method::GET, "/api/v1/account-policy"),
            OperationClass::AccountPolicySync
        );
    }

    #[test]
    fn signals_emit_without_failing_when_the_collector_is_down() {
        let (runtime, signals) = test_signals();
        signals.record_authentication("invalid_token", CORRELATION);
        signals.record_identity_resolution(
            IdentityResolutionApplicationError::MappingConflict,
            CORRELATION,
        );
        signals.record_profile_read("ok", CORRELATION);
        signals.record_graceful_shutdown();
        OutboxWorkerSignals::emit(&signals, OutboxWorkerSignal::DeliverySucceeded);
        RetentionWorkerSignals::emit(&signals, RetentionWorkerSignal::Idle);
        ExperimentAnalysisWorkerSignals::emit(
            &signals,
            ExperimentAnalysisWorkerSignal::Persisted {
                decision: ExperimentDecision::Inconclusive,
            },
        );
        ExperimentAnalysisWorkerSignals::emit(
            &signals,
            ExperimentAnalysisWorkerSignal::DerivedOutcomes {
                abandonments: 2,
                completions: 3,
            },
        );
        runtime.shutdown();
    }

    #[test]
    fn json_logs_may_carry_correlation_without_metric_label_constructor() {
        let buf = BufferWriter(Arc::new(Mutex::new(Vec::new())));
        let subscriber = Registry::default().with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
        tracing::subscriber::with_default(subscriber, || {
            ObservabilitySignals::process().record_authentication("token_expired", CORRELATION);
        });
        let bytes = buf.0.lock().expect("buffer lock").clone();
        let line = String::from_utf8(bytes).expect("utf8");
        let parsed: Value = serde_json::from_str(line.trim()).expect("json");
        assert_eq!(parsed["fields"]["correlation_id"], CORRELATION);
        assert_eq!(parsed["fields"]["result_code"], "token_expired");
        assert_eq!(parsed["fields"]["operation_class"], "authentication");
        assert!(!line.contains("Bearer "));
        assert!(!line.to_ascii_lowercase().contains("subject"));
    }

    #[test]
    fn duration_histograms_use_second_based_buckets() {
        use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
        use opentelemetry_sdk::metrics::{InMemoryMetricExporter, SdkMeterProvider};

        let exporter = InMemoryMetricExporter::default();
        let provider = SdkMeterProvider::builder()
            .with_periodic_exporter(exporter.clone())
            .build();
        let signals = ObservabilitySignals::from_meter(provider.meter("buckets_test"));
        signals.record_http(
            OperationClass::HealthLive,
            HttpResultClass::Ok,
            Duration::from_millis(30),
            None,
        );
        signals.record_vocabulary_request(
            VocabularyOperation::Lookup,
            "ok",
            None,
            Duration::from_millis(30),
            CORRELATION,
        );
        provider.force_flush().expect("flush");

        let exported = exporter.get_finished_metrics().expect("metrics");
        let mut checked = Vec::new();
        for metric in exported
            .iter()
            .flat_map(|resource| resource.scope_metrics())
            .flat_map(|scope| scope.metrics())
        {
            let AggregatedMetrics::F64(MetricData::Histogram(histogram)) = metric.data() else {
                continue;
            };
            let point = histogram.data_points().next().expect("data point");
            assert_eq!(
                point.bounds().collect::<Vec<_>>(),
                DURATION_BUCKETS_SECONDS.to_vec()
            );
            assert_eq!(
                point.bucket_counts().nth(3),
                Some(1),
                "30 ms belongs to the 0.025-0.05 s bucket"
            );
            checked.push(metric.name().to_owned());
        }
        checked.sort();
        assert_eq!(
            checked,
            [
                "lewo.http.request.duration_seconds",
                "vocabulary_request_duration_seconds"
            ]
        );
    }

    #[test]
    fn idle_worker_polls_stay_below_the_info_log_level() {
        use tracing_subscriber::filter::LevelFilter;

        let buf = BufferWriter(Arc::new(Mutex::new(Vec::new())));
        let subscriber = Registry::default().with(LevelFilter::INFO).with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
        let (runtime, signals) = test_signals();
        let backlog = |eligible_count| OutboxWorkerSignal::Backlog {
            eligible_count,
            delayed_count: 0,
            exhausted_count: 0,
        };
        tracing::subscriber::with_default(subscriber, || {
            OutboxWorkerSignals::emit(&signals, OutboxWorkerSignal::ClaimIdle);
            OutboxWorkerSignals::emit(&signals, backlog(0));
            RetentionWorkerSignals::emit(&signals, RetentionWorkerSignal::Idle);
            OutboxWorkerSignals::emit(&signals, backlog(2));
            OutboxWorkerSignals::emit(&signals, OutboxWorkerSignal::OutboxUnavailable);
        });
        runtime.shutdown();
        let bytes = buf.0.lock().expect("buffer lock").clone();
        let codes: Vec<String> = String::from_utf8(bytes)
            .expect("utf8")
            .lines()
            .map(|line| {
                let parsed: Value = serde_json::from_str(line).expect("json");
                parsed["fields"]["result_code"]
                    .as_str()
                    .expect("result_code")
                    .to_owned()
            })
            .collect();
        assert_eq!(codes, ["backlog", "unavailable"]);
    }

    #[test]
    fn account_policy_http_errors_stay_out_of_the_product_error_rate() {
        let (runtime, signals) = test_signals();
        for _ in 0..50 {
            signals.record_http(
                OperationClass::AccountPolicySync,
                HttpResultClass::ServerError,
                Duration::from_millis(5),
                None,
            );
        }
        let fired = signals
            .fault_alert_monitor()
            .observe_rate_sample("server_error", SystemTime::now());
        assert!(fired.is_empty(), "one product error is below 20 attempts");
        runtime.shutdown();
    }

    #[test]
    fn full_application_instruments_requests_outside_auth_and_policy() {
        let source = include_str!("../composition/application.rs");
        let wrapped = ".layer(middleware::from_fn(instrument_http))";
        for routes in [
            "layer_protected_api(api, &parts, with_full_route_controls)",
            "assemble_policy_api_routes(&parts)",
        ] {
            let after = source.split(routes).nth(1).expect("routes are assembled");
            assert!(
                after.trim_start().starts_with(wrapped),
                "{routes} must be wrapped by instrument_http"
            );
        }
    }

    #[tokio::test]
    async fn http_middleware_records_closed_classes_and_preserves_the_response() {
        let app = Router::new()
            .route("/api/v1/language-profile", get(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn(instrument_http));
        let response = app
            .oneshot(
                HttpRequest::builder()
                    .uri("/api/v1/language-profile")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("oneshot");
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn worker_backlog_reason_is_closed() {
        assert_eq!(outbox_backlog_reason(0, 0, 1), "retry_exhausted");
        assert_eq!(outbox_backlog_reason(0, 4, 0), "delayed");
        assert_eq!(outbox_backlog_reason(2, 0, 0), "eligible");
        assert_eq!(outbox_backlog_reason(0, 0, 0), "empty");
    }

    #[test]
    fn exact_replay_mutations_use_a_closed_retry_result_code() {
        assert_eq!(
            profile_mutate_success_result_code(true, false, true),
            "accepted_exact_retry"
        );
        assert_eq!(
            profile_mutate_success_result_code(true, false, false),
            "accepted_exact_retry"
        );
        assert_eq!(
            profile_mutate_success_result_code(true, true, false),
            "unchanged_exact_retry"
        );
        assert_eq!(
            profile_mutate_success_result_code(false, false, true),
            "accepted_first"
        );
        assert_eq!(
            profile_mutate_success_result_code(false, false, false),
            "accepted"
        );
        assert_eq!(
            profile_mutate_success_result_code(false, true, false),
            "unchanged"
        );
    }

    #[test]
    fn derived_abandonment_is_distinct_from_explicit_exit_and_completion() {
        assert_eq!(
            derived_outcome_result_code(CountedExposureOutcomeKind::Completed),
            "completion_associated"
        );
        assert_eq!(
            derived_outcome_result_code(CountedExposureOutcomeKind::Abandoned {
                exit_reason: None
            }),
            "derived_abandonment"
        );
        assert_eq!(
            derived_outcome_result_code(CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }),
            "derived_abandonment"
        );
        assert_ne!(
            derived_outcome_result_code(CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }),
            "explicit_exit"
        );
        assert_eq!(
            derived_abandonment_reason(CountedExposureOutcomeKind::Abandoned { exit_reason: None }),
            Some("window_elapsed")
        );
        assert_eq!(
            derived_abandonment_reason(CountedExposureOutcomeKind::Abandoned {
                exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
            }),
            Some("user_selected_exit")
        );
        assert_eq!(
            derived_abandonment_reason(CountedExposureOutcomeKind::Completed),
            None
        );

        let buf = BufferWriter(Arc::new(Mutex::new(Vec::new())));
        let subscriber = Registry::default().with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_writer(buf.clone()),
        );
        tracing::subscriber::with_default(subscriber, || {
            ObservabilitySignals::process()
                .record_derived_counted_outcome(CountedExposureOutcomeKind::Completed);
            ObservabilitySignals::process().record_derived_counted_outcome(
                CountedExposureOutcomeKind::Abandoned {
                    exit_reason: Some(IngestedOnboardingExitReason::UserSelectedExit),
                },
            );
            ExperimentAnalysisWorkerSignals::emit(
                ObservabilitySignals::process(),
                ExperimentAnalysisWorkerSignal::DerivedOutcomes {
                    abandonments: 4,
                    completions: 7,
                },
            );
        });
        let bytes = buf.0.lock().expect("buffer lock").clone();
        let line = String::from_utf8(bytes).expect("utf8");
        let result_codes: Vec<String> = line
            .lines()
            .filter_map(|entry| {
                serde_json::from_str::<Value>(entry)
                    .ok()
                    .and_then(|parsed| parsed["fields"]["result_code"].as_str().map(str::to_owned))
            })
            .collect();
        assert!(
            result_codes
                .iter()
                .any(|code| code == "derived_abandonment"),
            "derived abandonment must be a closed result code: {line}"
        );
        assert!(
            line.contains("window_elapsed") || line.contains("user_selected_exit"),
            "derived abandonment must carry a closed decision reason: {line}"
        );
        assert!(
            result_codes.iter().all(|code| code != "explicit_exit"),
            "derived abandonment must not reuse explicit_exit: {line}"
        );
        assert!(
            result_codes
                .iter()
                .all(|code| code != "completion_associated"),
            "derived abandonment must not reuse ingest completion: {line}"
        );
    }

    fn policy_state(state: &'static str) -> PolicyState {
        PolicyState {
            state,
            email_verified: true,
            documents: vec![Document {
                purpose: "terms".to_owned(),
                version: "terms-v1".to_owned(),
                digest: "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
                    .to_owned(),
                locale: "en".to_owned(),
                source: "https://lewo.app/legal/terms".to_owned(),
                required: true,
            }],
            adult_confirmed: true,
            analytics: false,
            marketing: false,
        }
    }

    fn policy_signal(
        result: &Result<PolicyState, PolicyError>,
        retry: PolicyRetryClass,
    ) -> PolicySyncSignal {
        PolicySyncSignal::from_result(result, retry, Duration::from_millis(4))
    }

    fn policy_alerts(signals: &ObservabilitySignals) -> Vec<FaultAlertKind> {
        signals.account_policy_alert_monitor().emitted_alerts()
    }

    fn product_alerts(signals: &ObservabilitySignals) -> Vec<FaultAlertKind> {
        signals.fault_alert_monitor().emitted_alerts()
    }

    fn assert_product_monitor_untouched(signals: &ObservabilitySignals) {
        assert!(
            product_alerts(signals).is_empty(),
            "account-policy samples must stay off the onboarding and screen alert monitor"
        );
    }

    fn recorded_onboarding() -> IngestOnboardingEventOutcome {
        IngestOnboardingEventOutcome::Recorded {
            event_id: IngestedOnboardingEventId::from_bytes([0x21; 16]),
            received_at: ServerInstant::from_unix_micros(1_800_000_000_000_000),
        }
    }

    fn onboarding_sync_failed(attempt_number: u8) -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::SynchronizationFailed {
            operation_id: OperationId::from_bytes([0x31; 16]),
            result_code: IngestedSynchronizationFailureCode::ResourceNotFound,
            retryable: true,
            attempt_number,
            experiment: None,
        }
    }

    fn onboarding_started() -> IngestedOnboardingEventBody {
        IngestedOnboardingEventBody::OnboardingStarted {
            operation_id: OperationId::from_bytes([0x31; 16]),
            experiment: None,
        }
    }

    fn record_onboarding_sync_failure(signals: &ObservabilitySignals, attempt_number: u8) {
        signals.record_onboarding_event(
            &onboarding_sync_failed(attempt_number),
            &recorded_onboarding(),
            ClientPlatform::Web,
            "1",
            CORRELATION,
        );
    }

    fn record_onboarding_success(signals: &ObservabilitySignals) {
        signals.record_onboarding_event(
            &onboarding_started(),
            &recorded_onboarding(),
            ClientPlatform::Web,
            "1",
            CORRELATION,
        );
    }

    fn record_eligibility_fallback(signals: &ObservabilitySignals) {
        signals.record_screen_issued(
            ExperimentDelivery::GuidedWithoutAssignment {
                reason: GuidedWithoutAssignmentReason::EligibilityUnknown,
            },
            CORRELATION,
        );
    }

    #[test]
    fn account_policy_four_sync_failures_do_not_alert() {
        let (_runtime, signals) = test_signals();
        let failure = Err(PolicyError::Unavailable);
        for _ in 0..4 {
            signals.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        assert!(!policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures));
        assert!(!policy_alerts(&signals).contains(&FaultAlertKind::FallbackOrErrorRate));
        assert_product_monitor_untouched(&signals);
    }

    #[test]
    fn account_policy_five_consecutive_sync_failures_alert_and_success_resets() {
        let (_runtime, signals) = test_signals();
        let failure = Err(PolicyError::Unavailable);
        for _ in 0..4 {
            signals.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        let eligible = Ok(policy_state("eligible"));
        signals.record_account_policy_sync(policy_signal(&eligible, PolicyRetryClass::Applied));
        for _ in 0..4 {
            signals.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        assert!(
            !policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "a successful sync must reset the consecutive-failure streak"
        );
        signals
            .record_account_policy_sync(policy_signal(&failure, PolicyRetryClass::ProvisionRetry));
        assert!(policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures));
        assert_product_monitor_untouched(&signals);
    }

    #[test]
    fn account_policy_unavailable_state_counts_as_a_sync_failure() {
        let (_runtime, signals) = test_signals();
        let unavailable = Ok(PolicyState::unavailable());
        for _ in 0..5 {
            signals.record_account_policy_sync(policy_signal(&unavailable, PolicyRetryClass::None));
        }
        assert_eq!(
            PolicySyncOutcome::from_result(&unavailable).alert_result_code(),
            "synchronization_failure"
        );
        assert!(policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures));
        assert_product_monitor_untouched(&signals);
    }

    #[test]
    fn account_policy_failure_rate_uses_existing_twenty_attempt_threshold() {
        let (_runtime, below) = test_signals();
        let failure = Err(PolicyError::Unavailable);
        let eligible = Ok(policy_state("eligible"));
        below.record_account_policy_sync(policy_signal(&failure, PolicyRetryClass::ProvisionRetry));
        for _ in 0..19 {
            below.record_account_policy_sync(policy_signal(&eligible, PolicyRetryClass::None));
        }
        assert!(
            !policy_alerts(&below).contains(&FaultAlertKind::FallbackOrErrorRate),
            "exactly 5% (1/20) must stay under the existing rate alert"
        );
        assert_product_monitor_untouched(&below);

        let (_runtime, above) = test_signals();
        for _ in 0..2 {
            above.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        for _ in 0..18 {
            above.record_account_policy_sync(policy_signal(
                &eligible,
                PolicyRetryClass::ExactReplay,
            ));
        }
        assert!(
            policy_alerts(&above).contains(&FaultAlertKind::FallbackOrErrorRate),
            "2/20 sync failures must raise the >5% alert"
        );
        assert!(
            !policy_alerts(&above).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "two failures must not satisfy the five-consecutive alert"
        );
        assert_product_monitor_untouched(&above);
    }

    #[test]
    fn onboarding_consecutive_alert_survives_preceding_eligible_policy_sync() {
        let (_runtime, signals) = test_signals();
        let eligible = Ok(policy_state("eligible"));
        for attempt in 1..=5 {
            signals.record_account_policy_sync(policy_signal(&eligible, PolicyRetryClass::Applied));
            record_onboarding_sync_failure(&signals, attempt);
        }
        assert!(
            product_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "eligible policy syncs must not reset the onboarding consecutive-sync streak"
        );
        assert!(
            !policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "eligible policy syncs are not account-policy failures"
        );

        let (_runtime, isolated) = test_signals();
        for attempt in 1..=4 {
            record_onboarding_sync_failure(&isolated, attempt);
        }
        isolated.record_account_policy_sync(policy_signal(
            &Err(PolicyError::Unavailable),
            PolicyRetryClass::ProvisionRetry,
        ));
        assert!(
            !product_alerts(&isolated).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "an account-policy failure must not extend the onboarding streak"
        );
        assert!(
            !policy_alerts(&isolated).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "one policy failure must stay below the five-consecutive threshold"
        );
    }

    #[test]
    fn account_policy_consecutive_alert_survives_interleaved_onboarding_success() {
        let (_runtime, signals) = test_signals();
        let failure = Err(PolicyError::Unavailable);
        for _ in 0..5 {
            record_onboarding_success(&signals);
            signals.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        assert!(
            policy_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "onboarding successes must not reset the account-policy failure streak"
        );
        assert!(
            !product_alerts(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "account-policy failures must not extend the onboarding streak"
        );

        let (_runtime, isolated) = test_signals();
        for _ in 0..4 {
            isolated.record_account_policy_sync(policy_signal(
                &failure,
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        record_onboarding_sync_failure(&isolated, 1);
        assert!(
            !policy_alerts(&isolated).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "an onboarding synchronization failure must not extend the policy streak"
        );
        assert!(
            !product_alerts(&isolated).contains(&FaultAlertKind::ConsecutiveSyncFailures),
            "one onboarding synchronization failure stays below the threshold"
        );
    }

    #[test]
    fn policy_samples_do_not_dilute_or_inflate_the_existing_fallback_rate() {
        let (_runtime, diluted) = test_signals();
        let eligible = Ok(policy_state("eligible"));
        for _ in 0..2 {
            record_eligibility_fallback(&diluted);
        }
        for _ in 0..18 {
            record_onboarding_success(&diluted);
        }
        for _ in 0..20 {
            diluted.record_account_policy_sync(policy_signal(&eligible, PolicyRetryClass::None));
        }
        assert!(
            product_alerts(&diluted).contains(&FaultAlertKind::FallbackOrErrorRate),
            "20 eligible policy syncs must not dilute a 2/20 fallback rate below the alert"
        );
        assert!(
            !policy_alerts(&diluted).contains(&FaultAlertKind::FallbackOrErrorRate),
            "eligible policy syncs are not account-policy failures"
        );

        let (_runtime, inflated) = test_signals();
        record_eligibility_fallback(&inflated);
        for _ in 0..19 {
            record_onboarding_success(&inflated);
        }
        inflated.record_account_policy_sync(policy_signal(
            &Err(PolicyError::Unavailable),
            PolicyRetryClass::ProvisionRetry,
        ));
        assert!(
            !product_alerts(&inflated).contains(&FaultAlertKind::FallbackOrErrorRate),
            "a policy failure must not push the existing 1/20 rate over 5%"
        );

        let (_runtime, policy_only) = test_signals();
        for _ in 0..40 {
            record_onboarding_success(&policy_only);
        }
        for _ in 0..2 {
            policy_only.record_account_policy_sync(policy_signal(
                &Err(PolicyError::Unavailable),
                PolicyRetryClass::ProvisionRetry,
            ));
        }
        for _ in 0..18 {
            policy_only.record_account_policy_sync(policy_signal(
                &eligible,
                PolicyRetryClass::ExactReplay,
            ));
        }
        assert!(
            policy_alerts(&policy_only).contains(&FaultAlertKind::FallbackOrErrorRate),
            "the policy rate denominator is account-policy sync attempts only"
        );
        assert!(
            !product_alerts(&policy_only).contains(&FaultAlertKind::FallbackOrErrorRate),
            "policy failures must stay out of the existing fallback rate"
        );
    }

    #[test]
    fn account_policy_sync_logs_stay_closed_and_can_inherit_correlation() {
        let (_runtime, signals) = test_signals();
        let buf = BufferWriter(Arc::new(Mutex::new(Vec::new())));
        let subscriber = Registry::default().with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_ansi(false)
                .with_span_list(true)
                .with_writer(buf.clone()),
        );
        let eligible = Ok(policy_state("subscription_required"));
        tracing::subscriber::with_default(subscriber, || {
            let span = tracing::info_span!(
                "http.request",
                correlation_id = CORRELATION,
                operation_class = "account_policy_sync",
            );
            span.in_scope(|| {
                PolicyTelemetrySink::record_policy_sync(
                    &signals,
                    policy_signal(&eligible, PolicyRetryClass::ExactReplay),
                );
            });
        });
        let bytes = buf.0.lock().expect("buffer lock").clone();
        let line = String::from_utf8(bytes).expect("utf8");
        assert!(line.contains("account_policy.sync"), "{line}");
        assert!(line.contains("subscription_required"), "{line}");
        assert!(line.contains("exact_replay"), "{line}");
        assert!(line.contains(CORRELATION), "{line}");
        assert!(!line.contains("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"));
        assert!(!line.contains("https://lewo.app/legal/terms"));
        let lowered = line.to_ascii_lowercase();
        assert!(!lowered.contains("subject"));
        assert!(!lowered.contains("email"));
        assert!(!lowered.contains("token"));
        assert!(!lowered.contains("password"));
        assert!(!lowered.contains("fingerprint"));
        assert!(!lowered.contains("bearer"));
        assert!(!line.contains("label(\"correlation_id\""));
    }
}
