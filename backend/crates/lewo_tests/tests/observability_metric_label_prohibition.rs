//! T274 metric-label prohibition suite (`observability_*`).
//!
//! FR-OBS-003 / RISK-013: user, subject, operation, event, session, assignment,
//! correlation, and trace identifiers MUST NOT be metric labels. They MAY appear
//! in access-controlled logs or traces.

use std::time::Duration;

use api_runtime::observability::{
    ALLOWED_METRIC_LABEL_KEYS, FORBIDDEN_METRIC_LABEL_KEYS, HttpResultClass, ObservabilitySignals,
    OperationClass, is_forbidden_metric_label,
};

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
