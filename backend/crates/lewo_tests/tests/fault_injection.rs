//! T282 fault-injection suite (`fault_injection_*`).
//!
//! FR-OBS-004 / RISK-013 / quickstart §10: every mapping-conflict attempt emits a
//! redacted security alert; five consecutive synchronization failures alert from the
//! T273 recording path; fallback/error rates alert from that same path only when they
//! exceed 5% across at least 20 attempts in 24 hours.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use api_runtime::observability::{
    CONSECUTIVE_SYNC_FAILURE_THRESHOLD, FALLBACK_ERROR_MIN_ATTEMPTS,
    FALLBACK_ERROR_RATE_PERCENT_THRESHOLD, FALLBACK_ERROR_WINDOW, FaultAlertKind, HttpResultClass,
    ObservabilitySignals, OperationClass, is_fallback_or_error,
};
use async_trait::async_trait;
use identity_access::application::ports::{
    AppendIdentityAuditRecord, IdentityAudit, IdentityAuditAppended, IdentityAuditCorrelationId,
    IdentityAuditError, IdentityResolutionApplicationError,
};
use identity_access::application::{IdentityAuditPolicy, MappingConflictAlert};
use identity_access::domain::mapping_conflict::{MappingConflict, MappingConflictKind};
use onboarding::application::{
    ClientPlatform, IngestOnboardingEventOutcome, IngestedOnboardingEventBody,
    IngestedOnboardingEventId, IngestedSafeFallbackReason, IngestedSynchronizationFailureCode,
};
use onboarding::domain::screen_document::{ExperimentDelivery, GuidedWithoutAssignmentReason};
use shared_kernel::ServerInstant;

const SIGNALS_SOURCE: &str = include_str!("../../api_runtime/src/observability/signals.rs");
const CORRELATION: IdentityAuditCorrelationId = IdentityAuditCorrelationId([0x4d; 16]);
const CORRELATION_TEXT: &str = "4d4d4d4d-4d4d-4d4d-8d4d-4d4d4d4d4d4d";
const NOW_MICROS: i64 = 1_800_000_000_000_000;

#[derive(Default)]
struct RecordingAudit {
    records: Mutex<Vec<AppendIdentityAuditRecord>>,
}

#[async_trait]
impl IdentityAudit for RecordingAudit {
    async fn append(
        &self,
        record: AppendIdentityAuditRecord,
    ) -> Result<IdentityAuditAppended, IdentityAuditError> {
        self.records.lock().expect("audit lock").push(record);
        Ok(IdentityAuditAppended)
    }
}

impl RecordingAudit {
    fn records_for(&self, category: &str) -> Vec<AppendIdentityAuditRecord> {
        self.records
            .lock()
            .expect("audit lock")
            .iter()
            .filter(|record| record.category.as_str() == category)
            .cloned()
            .collect()
    }
}

fn mapping_conflict_alert(audit: Arc<RecordingAudit>) -> MappingConflictAlert {
    let policy = IdentityAuditPolicy::new(audit, "synthetic_producer", "audit-rule-v1")
        .expect("audit policy");
    MappingConflictAlert::new(policy)
}

fn assert_redacted_mapping_conflict_alert(
    record: &AppendIdentityAuditRecord,
    expected_reason: &str,
) {
    assert!(
        record.product_user_id.is_none(),
        "conflict alert must not carry a ProductUser identifier"
    );
    assert!(
        record.details.is_empty(),
        "conflict alert must not carry competing mapping details"
    );
    assert_eq!(record.reason.as_str(), expected_reason);
    assert_eq!(record.outcome.as_str(), "denied");
    assert_eq!(record.correlation_id, Some(CORRELATION));
    let serialized = format!("{record:?}");
    assert!(
        !serialized.to_ascii_lowercase().contains("subject"),
        "conflict alert debug must not expose a subject"
    );
    assert!(
        !serialized.contains("issuer"),
        "conflict alert debug must not expose an issuer"
    );
}

fn recorded_outcome() -> IngestOnboardingEventOutcome {
    IngestOnboardingEventOutcome::Recorded {
        event_id: IngestedOnboardingEventId::from_bytes([0x21; 16]),
        received_at: ServerInstant::from_unix_micros(NOW_MICROS),
    }
}

fn operation_id() -> onboarding::domain::screen_document::OperationId {
    onboarding::domain::screen_document::OperationId::from_bytes([0x31; 16])
}

fn sync_failed_body(attempt_number: u8) -> IngestedOnboardingEventBody {
    IngestedOnboardingEventBody::SynchronizationFailed {
        operation_id: operation_id(),
        result_code: IngestedSynchronizationFailureCode::ResourceNotFound,
        retryable: true,
        attempt_number,
        experiment: None,
    }
}

fn fallback_body() -> IngestedOnboardingEventBody {
    IngestedOnboardingEventBody::SafeFallbackRendered {
        operation_id: None,
        reason: IngestedSafeFallbackReason::DocumentIncompatible,
        failed_section_id: None,
        experiment: None,
    }
}

fn started_body() -> IngestedOnboardingEventBody {
    IngestedOnboardingEventBody::OnboardingStarted {
        operation_id: operation_id(),
        experiment: None,
    }
}

fn test_signals() -> ObservabilitySignals {
    ObservabilitySignals::from_process_meter()
}

fn inject_sync_failure(signals: &ObservabilitySignals, attempt_number: u8) {
    signals.record_onboarding_event(
        &sync_failed_body(attempt_number),
        &recorded_outcome(),
        ClientPlatform::Web,
        "1",
        CORRELATION_TEXT,
    );
}

fn inject_document_fallback(signals: &ObservabilitySignals) {
    signals.record_onboarding_event(
        &fallback_body(),
        &recorded_outcome(),
        ClientPlatform::Web,
        "1",
        CORRELATION_TEXT,
    );
}

fn inject_started_ok(signals: &ObservabilitySignals) {
    signals.record_onboarding_event(
        &started_body(),
        &recorded_outcome(),
        ClientPlatform::Web,
        "1",
        CORRELATION_TEXT,
    );
}

fn inject_http_server_error(signals: &ObservabilitySignals) {
    signals.record_http(
        OperationClass::OnboardingEvent,
        HttpResultClass::ServerError,
        Duration::from_millis(1),
        Some(CORRELATION_TEXT),
    );
}

fn inject_guided_fallback(signals: &ObservabilitySignals) {
    signals.record_screen_issued(
        ExperimentDelivery::GuidedWithoutAssignment {
            reason: GuidedWithoutAssignmentReason::EligibilityUnknown,
        },
        CORRELATION_TEXT,
    );
}

fn emitted(signals: &ObservabilitySignals) -> Vec<FaultAlertKind> {
    signals.fault_alert_monitor().emitted_alerts()
}

fn production_signals_source() -> &'static str {
    SIGNALS_SOURCE
        .split("#[cfg(test)]")
        .next()
        .expect("production signals source")
}

fn assert_wired_to_runtime_recording() {
    let production = production_signals_source();
    assert!(
        production.contains("dispatch_fault_observation"),
        "T273 recording must invoke the FR-OBS-004 evaluator"
    );
    assert!(
        production.contains("observability.fault_alert"),
        "threshold crossings must emit the monitoring-configuration alert sink"
    );
}

#[tokio::test]
async fn fault_injection_mapping_conflict_emits_redacted_alert() {
    let recorder = Arc::new(RecordingAudit::default());
    let alert = mapping_conflict_alert(recorder.clone());
    alert
        .emit(
            MappingConflict::new(MappingConflictKind::AmbiguousMapping),
            Some(CORRELATION),
        )
        .await
        .expect("conflict alert");
    ObservabilitySignals::process().record_identity_resolution(
        IdentityResolutionApplicationError::MappingConflict,
        CORRELATION_TEXT,
    );

    let alerts = recorder.records_for("mapping_conflict");
    assert_eq!(alerts.len(), 1, "one conflict attempt emits one alert");
    assert_redacted_mapping_conflict_alert(&alerts[0], "ambiguous_mapping");
    assert!(
        production_signals_source().contains("\"mapping_conflict\""),
        "T273 must expose mapping_conflict as a closed result code"
    );
}

#[tokio::test]
async fn fault_injection_mapping_conflict_alerts_on_every_kind_and_attempt() {
    let recorder = Arc::new(RecordingAudit::default());
    let alert = mapping_conflict_alert(recorder.clone());
    let kinds = [
        MappingConflictKind::AmbiguousMapping,
        MappingConflictKind::UnresolvableWinner,
        MappingConflictKind::CorruptState,
    ];
    for kind in kinds {
        alert
            .emit(MappingConflict::new(kind), Some(CORRELATION))
            .await
            .expect("conflict alert");
        alert
            .emit(MappingConflict::new(kind), Some(CORRELATION))
            .await
            .expect("retry still alerts");
    }
    let alerts = recorder.records_for("mapping_conflict");
    assert_eq!(
        alerts.len(),
        kinds.len() * 2,
        "every conflicting attempt emits exactly one alert"
    );
    let expected_reasons = [
        "ambiguous_mapping",
        "ambiguous_mapping",
        "unresolvable_winner",
        "unresolvable_winner",
        "corrupt_state",
        "corrupt_state",
    ];
    for (record, reason) in alerts.iter().zip(expected_reasons) {
        assert_redacted_mapping_conflict_alert(record, reason);
    }
}

#[test]
fn fault_injection_four_consecutive_sync_failures_do_not_alert() {
    assert_eq!(CONSECUTIVE_SYNC_FAILURE_THRESHOLD, 5);
    assert_wired_to_runtime_recording();
    let signals = test_signals();
    for attempt in 1..=4 {
        inject_sync_failure(&signals, attempt);
    }
    assert!(
        production_signals_source().contains("\"synchronization_failure\""),
        "T273 must map SynchronizationFailed onto synchronization_failure"
    );
    assert!(
        !emitted(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
        "four consecutive sync failures must stay below the CL-002 threshold"
    );
}

#[test]
fn fault_injection_five_consecutive_sync_failures_alert() {
    let signals = test_signals();
    for attempt in 1..=5 {
        inject_sync_failure(&signals, attempt);
    }
    assert!(
        emitted(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
        "five consecutive sync failures must raise the FR-OBS-004 alert from the recording path"
    );
}

#[test]
fn fault_injection_consecutive_sync_streak_resets_after_success() {
    let signals = test_signals();
    for attempt in 1..=4 {
        inject_sync_failure(&signals, attempt);
    }
    inject_started_ok(&signals);
    for attempt in 1..=4 {
        inject_sync_failure(&signals, attempt);
    }
    assert!(
        !emitted(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
        "a success recorded on the runtime path must reset the consecutive-sync streak"
    );

    inject_sync_failure(&signals, 5);
    assert!(
        emitted(&signals).contains(&FaultAlertKind::ConsecutiveSyncFailures),
        "five consecutive failures after the reset must alert from the recording path"
    );
}

#[test]
fn fault_injection_fallback_rate_below_min_attempts_does_not_alert() {
    assert_eq!(FALLBACK_ERROR_MIN_ATTEMPTS, 20);
    assert_eq!(FALLBACK_ERROR_RATE_PERCENT_THRESHOLD, 5);
    let signals = test_signals();
    for _ in 0..19 {
        inject_document_fallback(&signals);
    }
    assert!(
        production_signals_source().contains("\"document_fallback\""),
        "T273 must map SafeFallbackRendered onto document_fallback"
    );
    assert!(
        is_fallback_or_error("document_fallback"),
        "document fallback is a rate-hook failure"
    );
    assert!(
        !emitted(&signals).contains(&FaultAlertKind::FallbackOrErrorRate),
        "fewer than 20 attempts must not raise the rate alert even at 100% fallback"
    );
}

#[test]
fn fault_injection_fallback_rate_at_five_percent_does_not_alert() {
    let signals = test_signals();
    inject_document_fallback(&signals);
    for _ in 0..19 {
        inject_started_ok(&signals);
    }
    assert!(
        !emitted(&signals).contains(&FaultAlertKind::FallbackOrErrorRate),
        "exactly 5% (1/20) must not raise the >5% alert"
    );
}

#[test]
fn fault_injection_fallback_rate_above_five_percent_across_twenty_attempts_alerts() {
    let signals = test_signals();
    inject_document_fallback(&signals);
    inject_http_server_error(&signals);
    inject_guided_fallback(&signals);
    for _ in 0..17 {
        inject_started_ok(&signals);
    }
    assert!(is_fallback_or_error("server_error"));
    assert!(is_fallback_or_error("eligibility_fallback"));
    assert!(!is_fallback_or_error("started"));
    assert!(
        emitted(&signals).contains(&FaultAlertKind::FallbackOrErrorRate),
        "3/20 (15%) fallbacks/errors must raise the >5%/20/24h alert from the recording path"
    );
}

#[test]
fn fault_injection_fallback_rate_outside_24h_window_does_not_alert() {
    let signals = test_signals();
    let just_outside = SystemTime::now()
        .checked_sub(FALLBACK_ERROR_WINDOW + Duration::from_secs(1))
        .expect("24h window fits in SystemTime");
    signals.record_fault_outcome_at("document_fallback", just_outside);
    signals.record_fault_outcome_at("document_fallback", just_outside);
    inject_document_fallback(&signals);
    for _ in 0..19 {
        inject_started_ok(&signals);
    }
    assert!(
        !emitted(&signals).contains(&FaultAlertKind::FallbackOrErrorRate),
        "attempts older than 24h must be excluded; remaining 1/20 is not >5%"
    );
}
