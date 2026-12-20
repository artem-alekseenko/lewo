//! T274 metric-label prohibition suite (`observability_*`).
//!
//! FR-OBS-003 / RISK-013: user, subject, operation, event, session, assignment,
//! correlation, and trace identifiers MUST NOT be metric labels. They MAY appear
//! in access-controlled logs or traces.

use std::time::{Duration, UNIX_EPOCH};

use api_runtime::observability::{
    ALLOWED_METRIC_LABEL_KEYS, FORBIDDEN_METRIC_LABEL_KEYS, FaultAlertKind, HttpResultClass,
    KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD, KnowledgeSourceCallOutcome,
    NO_ACTIVE_SOURCE_VERSION_ALERT_RESULT_CODE, ObservabilitySignals, OperationClass,
    VocabularyOperation, is_forbidden_metric_label, knowledge_lookup_result,
    knowledge_source_label, quota_period_duration,
};
use knowledge::application::ports::store::LookupOutcome;
use knowledge::domain::provenance::SourceId;
use knowledge::interface::{LookupTelemetry, QuotaPeriod, SourceCallOutcome};

const SIGNALS_SOURCE: &str = include_str!("../../api_runtime/src/observability/signals.rs");

/// Identifier families named by T274 / FR-OBS-003 (correlation included by the task).
const FORBIDDEN_IDENTIFIER_FAMILIES: &[(&str, &[&str])] = &[
    ("user", &["user", "user_id", "product_user_id"]),
    ("subject", &["subject"]),
    ("operation", &["operation", "operation_id"]),
    ("event", &["event", "event_id"]),
    ("session", &["session", "session_id"]),
    ("assignment", &["assignment", "assignment_id"]),
    ("correlation", &["correlation", "correlation_id"]),
    ("trace", &["trace", "trace_id"]),
];

fn production_signals_source() -> &'static str {
    SIGNALS_SOURCE
        .split("#[cfg(test)]")
        .next()
        .expect("production signals source")
}

fn assert_rejected_as_metric_label(key: &str) {
    assert!(
        is_forbidden_metric_label(key),
        "{key} must be rejected as a metric label (FR-OBS-003)"
    );
    assert!(
        !ALLOWED_METRIC_LABEL_KEYS
            .iter()
            .any(|allowed| allowed.eq_ignore_ascii_case(key)),
        "{key} must not appear on the metric-label allowlist"
    );
}

fn family_keys(family: &str) -> &'static [&'static str] {
    for (name, keys) in FORBIDDEN_IDENTIFIER_FAMILIES {
        if *name == family {
            return keys;
        }
    }
    panic!("unknown identifier family {family}");
}

fn assert_family_rejected(family: &str) {
    let keys = family_keys(family);
    assert!(
        !keys.is_empty(),
        "family {family} must name at least one prohibited key"
    );
    for key in keys {
        assert_rejected_as_metric_label(key);
        let upper = key.to_ascii_uppercase();
        assert_rejected_as_metric_label(&upper);
        assert!(
            FORBIDDEN_METRIC_LABEL_KEYS
                .iter()
                .any(|forbidden| forbidden.eq_ignore_ascii_case(key)),
            "{key} must be listed in FORBIDDEN_METRIC_LABEL_KEYS"
        );
    }
}

fn label_constructor_keys(source: &str) -> Vec<&str> {
    let mut keys = Vec::new();
    let mut rest = source;
    let marker = "label(\"";
    while let Some(idx) = rest.find(marker) {
        rest = &rest[idx + marker.len()..];
        let Some(end) = rest.find('"') else {
            break;
        };
        keys.push(&rest[..end]);
        rest = &rest[end + 1..];
    }
    keys
}

#[test]
fn observability_user_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("user");
}

#[test]
fn observability_subject_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("subject");
}

#[test]
fn observability_operation_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("operation");
}

#[test]
fn observability_event_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("event");
}

#[test]
fn observability_session_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("session");
}

#[test]
fn observability_assignment_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("assignment");
}

#[test]
fn observability_correlation_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("correlation");
}

#[test]
fn observability_trace_ids_are_rejected_as_metric_labels() {
    assert_family_rejected("trace");
}

#[test]
fn observability_allowlisted_keys_exclude_forbidden_identifier_families() {
    for key in ALLOWED_METRIC_LABEL_KEYS {
        assert!(
            !is_forbidden_metric_label(key),
            "{key} must not be both allowlisted and forbidden"
        );
    }
    for key in FORBIDDEN_METRIC_LABEL_KEYS {
        assert_rejected_as_metric_label(key);
    }
    let listed_families: Vec<&str> = FORBIDDEN_IDENTIFIER_FAMILIES
        .iter()
        .map(|(family, _)| *family)
        .collect();
    assert_eq!(
        listed_families,
        [
            "user",
            "subject",
            "operation",
            "event",
            "session",
            "assignment",
            "correlation",
            "trace"
        ]
    );
}

#[test]
fn observability_production_metric_label_constructors_stay_on_allowlist() {
    let production = production_signals_source();
    let keys = label_constructor_keys(production);
    assert!(
        !keys.is_empty(),
        "production signals must construct at least one allowlisted metric label"
    );
    for key in keys {
        assert!(
            ALLOWED_METRIC_LABEL_KEYS.contains(&key),
            "production label(\"{key}\") is not on the FR-OBS-003 allowlist"
        );
        assert!(
            !is_forbidden_metric_label(key),
            "production label(\"{key}\") is a forbidden identifier family"
        );
    }
    for (family, family_keys) in FORBIDDEN_IDENTIFIER_FAMILIES {
        for key in *family_keys {
            assert!(
                !production.contains(&format!("label(\"{key}\"")),
                "production must not construct a {family} identifier metric label via label(\"{key}\")"
            );
        }
    }
}

/// 018 spec Observability metric names and their bounded label keys. The spec's
/// `operation` label is carried by the closed `operation_class` key.
const VOCABULARY_METRICS: &[(&str, &[&str])] = &[
    ("vocabulary_requests_total", &["operation_class", "outcome"]),
    ("vocabulary_request_duration_seconds", &["operation_class"]),
    ("knowledge_lookup_total", &["result"]),
    ("knowledge_source_calls_total", &["source", "outcome"]),
    ("knowledge_quota_used_ratio", &["source"]),
];

fn production_fn_body<'a>(production: &'a str, name: &str) -> &'a str {
    let start = production
        .find(&format!("pub fn {name}("))
        .unwrap_or_else(|| panic!("production signals define {name}"));
    let body = &production[start..];
    let end = body.find("\n    }\n").expect("function body end");
    &body[..end]
}

#[test]
fn observability_vocabulary_metrics_use_only_bounded_labels() {
    let production = production_signals_source();
    for (metric, keys) in VOCABULARY_METRICS {
        assert!(
            production.contains(&format!("\"{metric}\"")),
            "production signals must define the {metric} instrument"
        );
        for key in *keys {
            assert!(
                ALLOWED_METRIC_LABEL_KEYS.contains(key) && !is_forbidden_metric_label(key),
                "{metric} label {key} must be allowlisted and not an identifier family"
            );
        }
    }
    assert_rejected_as_metric_label("operation");
    for (_, keys) in VOCABULARY_METRICS {
        assert!(!keys.contains(&"operation"));
    }
    assert_eq!(
        knowledge_source_label("wiktionary-en-wiktextract"),
        "wiktionary-en-wiktextract"
    );
    assert_eq!(knowledge_source_label("unregistered-source-id"), "other");
    for outcome in [
        LookupOutcome::Found,
        LookupOutcome::Partial,
        LookupOutcome::NotFound,
        LookupOutcome::SourceUnavailable,
    ] {
        assert!(
            ["hit", "partial", "miss", "source_unavailable"]
                .contains(&knowledge_lookup_result(outcome))
        );
    }
}

#[test]
fn observability_vocabulary_request_log_carries_no_typed_text() {
    let production = production_signals_source();
    let body = production_fn_body(production, "record_vocabulary_request");
    for typed in ["form", "typed", "display_form", "text"] {
        assert!(
            !body.contains(&format!("{typed}:")) && !body.contains(&format!("{typed} =")),
            "vocabulary request log must not carry typed text ({typed})"
        );
    }
    for field in [
        "route",
        "outcome",
        "latency_ms",
        "source_outcome",
        "correlation_id",
    ] {
        assert!(
            body.contains(field),
            "vocabulary request log must carry {field}"
        );
    }
    let signals = ObservabilitySignals::process();
    signals.record_vocabulary_request(
        VocabularyOperation::Lookup,
        "ok",
        Some(LookupOutcome::Partial),
        Duration::from_millis(3),
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
    );
    signals.record_vocabulary_request(
        VocabularyOperation::CreateEntry,
        "language_set_changed",
        None,
        Duration::from_millis(3),
        "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee",
    );
    signals.record_knowledge_source_call(
        "wiktionary-en-wiktextract",
        KnowledgeSourceCallOutcome::SkippedByQuota,
    );
}

#[test]
fn observability_knowledge_quota_ratio_alerts_after_a_whole_period_at_or_above_threshold() {
    let period = Duration::from_secs(3600);
    let start = UNIX_EPOCH + Duration::from_secs(1_000_000);
    let signals = ObservabilitySignals::from_process_meter();
    let source = "wiktionary-en-wiktextract";
    assert_eq!(
        signals.record_knowledge_quota_used_ratio(source, 0.9, period, start),
        None
    );
    assert_eq!(
        signals.record_knowledge_quota_used_ratio(source, 0.95, period, start + period / 2),
        None,
        "half a period at or above 0.9 does not alert"
    );
    assert_eq!(
        signals.record_knowledge_quota_used_ratio(source, 0.91, period, start + period),
        Some(FaultAlertKind::KnowledgeQuotaRatio)
    );
    assert_eq!(
        signals.record_knowledge_quota_used_ratio(source, 0.99, period, start + period * 2),
        None,
        "one alert per streak"
    );

    let dipped = ObservabilitySignals::from_process_meter();
    assert_eq!(
        dipped.record_knowledge_quota_used_ratio(source, 0.95, period, start),
        None
    );
    assert_eq!(
        dipped.record_knowledge_quota_used_ratio(source, 0.89, period, start + period / 2),
        None
    );
    assert_eq!(
        dipped.record_knowledge_quota_used_ratio(source, 0.95, period, start + period),
        None,
        "a dip below 0.9 restarts the whole period"
    );
    assert!((KNOWLEDGE_QUOTA_RATIO_ALERT_THRESHOLD - 0.9).abs() < f64::EPSILON);
}

#[test]
fn observability_no_active_source_version_alerts() {
    let signals = ObservabilitySignals::from_process_meter();
    assert_eq!(
        signals.record_knowledge_active_source_versions(0),
        Some(FaultAlertKind::NoActiveSourceVersion)
    );
    assert_eq!(
        signals.record_knowledge_active_source_versions(0),
        None,
        "one alert until a version is active again"
    );
    assert_eq!(signals.record_knowledge_active_source_versions(1), None);
    assert_eq!(
        signals.record_knowledge_active_source_versions(0),
        Some(FaultAlertKind::NoActiveSourceVersion)
    );
    assert_eq!(
        FaultAlertKind::NoActiveSourceVersion.as_str(),
        NO_ACTIVE_SOURCE_VERSION_ALERT_RESULT_CODE
    );
}

#[test]
fn observability_knowledge_lookup_telemetry_drives_source_metrics_and_alerts() {
    let signals = ObservabilitySignals::from_process_meter();
    let telemetry: &dyn LookupTelemetry = &signals;
    let source = SourceId::parse("wiktionary-en-wiktextract").expect("source id");
    telemetry.source_call(&source, SourceCallOutcome::NoActiveVersion);
    assert_eq!(
        signals.record_knowledge_active_source_versions(0),
        None,
        "a no_active_version call already raised the alert"
    );
    telemetry.source_call(&source, SourceCallOutcome::Answered);
    assert_eq!(
        signals.record_knowledge_active_source_versions(0),
        Some(FaultAlertKind::NoActiveSourceVersion),
        "an answered call shows an active version and re-arms the alert"
    );
    for outcome in [
        SourceCallOutcome::Unavailable,
        SourceCallOutcome::QuotaExceeded,
        SourceCallOutcome::SkippedByQuota,
        SourceCallOutcome::TimedOut,
    ] {
        telemetry.source_call(&source, outcome);
    }

    let period = quota_period_duration(QuotaPeriod::HourlyUtc);
    assert_eq!(period, Duration::from_secs(3600));
    telemetry.quota_used_ratio(&source, 0.95, QuotaPeriod::HourlyUtc);
    let later = std::time::SystemTime::now() + period;
    assert_eq!(
        signals.record_knowledge_quota_used_ratio(source.as_str(), 0.95, period, later),
        Some(FaultAlertKind::KnowledgeQuotaRatio),
        "telemetry ratios feed the whole-period quota alert"
    );
}

#[test]
fn observability_vocabulary_signals_are_wired_into_production_paths() {
    let composition = include_str!("../../api_runtime/src/composition/vocabulary.rs");
    assert!(
        composition.contains(".with_telemetry(Arc::new(ObservabilitySignals::process().clone()))"),
        "the knowledge lookup reports to the process signals"
    );
    let guided = include_str!("../../api_runtime/src/composition/guided_application.rs");
    let layers = guided
        .split("pub(crate) fn layer_protected_api")
        .nth(1)
        .and_then(|body| {
            body.split("pub(crate) fn assemble_policy_api_routes")
                .next()
        })
        .expect("layer_protected_api body");
    let auth = layers.find("require_external_auth").expect("auth layer");
    let observe = layers
        .find("observe_vocabulary_requests")
        .expect("vocabulary observation layer");
    assert!(
        observe > auth,
        "vocabulary observation is layered last so it wraps every rejection"
    );
}

#[test]
fn observability_http_recording_keeps_correlation_out_of_metric_labels() {
    let correlation = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
    ObservabilitySignals::process().record_http(
        OperationClass::LanguageProfileRead,
        HttpResultClass::Ok,
        Duration::from_millis(1),
        Some(correlation),
    );
    ObservabilitySignals::process().record_authentication("invalid_token", correlation);
    let production = production_signals_source();
    assert!(
        production.contains("correlation_id"),
        "correlation identifiers may appear on logs/traces"
    );
    assert!(
        !production.contains("label(\"correlation_id\""),
        "correlation identifiers must not be metric labels"
    );
    assert!(
        !is_forbidden_metric_label("operation_class"),
        "closed operation_class remains an allowlisted metric label"
    );
    assert!(
        !is_forbidden_metric_label("result_code"),
        "closed result_code remains an allowlisted metric label"
    );
}
