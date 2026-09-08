//! Profile-outbox worker loop (T178, ADR-0001, ADR-0006, FR-OBS-002).
//!
//! Orchestrates claim → deliver → acknowledge/release/fail through public
//! application ports. SQL, locking, and private tables remain in the owning
//! modules. Registry registration and process lifecycle remain later tasks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use language_profile::application::{
    FirstLanguageSetAcceptedV1Envelope, OutboxAcknowledgement, OutboxFailure, OutboxRelease,
    ProfileOutbox, ProfileOutboxClaim, ProfileOutboxErrorCode, ProfileOutboxWatermark,
};
use onboarding::application::{
    DeliverProfileEvent, DeliverProfileEventError, DeliverProfileEventOutcome,
    FirstLanguageSetAcceptedV1, LanguageSetId as OnboardingLanguageSetId,
    ProfileCompletionSourceEventId,
};
use onboarding::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, ScreenDocumentId,
};

const ERROR_DELIVERY_UNAVAILABLE: &str = "delivery_unavailable";
const ERROR_DELIVERY_CONFLICT: &str = "delivery_conflict";
const ERROR_DELIVERY_INVALID: &str = "delivery_invalid";
const ERROR_CORRUPT_PROJECTION: &str = "corrupt_projection";

/// Default idle wait when a tick finds no claimable work.
pub const DEFAULT_IDLE_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// Cooperative stop flag. Construction does not spawn tasks.
#[derive(Clone, Debug, Default)]
pub struct OutboxWorkerStop {
    stop: Arc<AtomicBool>,
}

impl OutboxWorkerStop {
    #[must_use]
    pub fn new() -> Self {
        Self {
            stop: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub fn is_stop_requested(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

/// Bounded worker signals. Counts and closed reason codes only (FR-OBS-003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxWorkerSignal {
    Backlog {
        eligible_count: u64,
        delayed_count: u64,
        exhausted_count: u64,
    },
    RetryScheduled {
        attempt_count: i32,
    },
    RetryExhausted {
        attempt_count: i32,
    },
    DeliverySucceeded,
    ClaimIdle,
    OutboxUnavailable,
    AckPending,
}

/// Sink for bounded outbox-worker signals. Later observability wiring may adapt this.
pub trait OutboxWorkerSignals: Send + Sync {
    fn emit(&self, signal: OutboxWorkerSignal);
}

/// Discarding sink until process-level instrumentation is wired.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopOutboxWorkerSignals;

impl OutboxWorkerSignals for NoopOutboxWorkerSignals {
    fn emit(&self, _signal: OutboxWorkerSignal) {}
}

/// One claim/deliver/ack (or release/fail) cycle outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxWorkerTick {
    StoppedWithoutClaim,
    ReleasedForStop,
    Idle,
    Delivered,
    AlreadyDelivered,
    RetryScheduled { attempt_count: i32 },
    RetryExhausted { attempt_count: i32 },
    StaleClaim,
    OutboxUnavailable,
    AckPending,
}

/// Tokio poll loop over public language_profile and onboarding ports.
pub struct OutboxWorker {
    outbox: ProfileOutbox,
    deliver: DeliverProfileEvent,
    signals: Arc<dyn OutboxWorkerSignals>,
    idle_poll_interval: Duration,
}

impl OutboxWorker {
    #[must_use]
    pub fn new(
        outbox: ProfileOutbox,
        deliver: DeliverProfileEvent,
        signals: Arc<dyn OutboxWorkerSignals>,
        idle_poll_interval: Duration,
    ) -> Self {
        Self {
            outbox,
            deliver,
            signals,
            idle_poll_interval,
        }
    }

    /// Drain claimable work until [`OutboxWorkerStop::request_stop`]. Does not spawn.
    pub async fn run_until_stopped(&self, stop: &OutboxWorkerStop) {
        loop {
            if stop.is_stop_requested() {
                return;
            }
            let tick = self.tick(stop).await;
            match tick {
                OutboxWorkerTick::Delivered
                | OutboxWorkerTick::AlreadyDelivered
                | OutboxWorkerTick::RetryScheduled { .. }
                | OutboxWorkerTick::RetryExhausted { .. }
                | OutboxWorkerTick::StaleClaim
                | OutboxWorkerTick::AckPending => {}
                OutboxWorkerTick::Idle
                | OutboxWorkerTick::OutboxUnavailable
                | OutboxWorkerTick::StoppedWithoutClaim
                | OutboxWorkerTick::ReleasedForStop => {
                    if stop.is_stop_requested() {
                        return;
                    }
                    tokio::time::sleep(self.idle_poll_interval).await;
                }
            }
        }
    }

    /// One bounded orchestration cycle. Never queries another module's private tables.
    pub async fn tick(&self, stop: &OutboxWorkerStop) -> OutboxWorkerTick {
        if stop.is_stop_requested() {
            return OutboxWorkerTick::StoppedWithoutClaim;
        }

        let claimed = match self.outbox.claim_available().await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => {
                self.signals.emit(OutboxWorkerSignal::ClaimIdle);
                self.emit_backlog().await;
                return OutboxWorkerTick::Idle;
            }
            Err(_) => {
                return self.outbox_unavailable().await;
            }
        };

        if stop.is_stop_requested() {
            return self.release_for_stop(claimed.claim()).await;
        }

        let event = match map_envelope(claimed.envelope()) {
            Ok(event) => event,
            Err(code) => {
                return self.record_delivery_failure(claimed.claim(), code).await;
            }
        };

        match self.deliver.deliver(event).await {
            Ok(DeliverProfileEventOutcome::Created) => {
                self.acknowledge_after_delivery(claimed.claim(), false)
                    .await
            }
            Ok(DeliverProfileEventOutcome::AlreadyPresent) => {
                self.acknowledge_after_delivery(claimed.claim(), true).await
            }
            Err(error) => {
                self.record_delivery_failure(claimed.claim(), delivery_error_code(error))
                    .await
            }
        }
    }

    async fn acknowledge_after_delivery(
        &self,
        claim: &ProfileOutboxClaim,
        already_present: bool,
    ) -> OutboxWorkerTick {
        match self.outbox.acknowledge(claim).await {
            Ok(
                OutboxAcknowledgement::Acknowledged | OutboxAcknowledgement::AlreadyAcknowledged,
            ) => {
                self.signals.emit(OutboxWorkerSignal::DeliverySucceeded);
                self.emit_backlog().await;
                if already_present {
                    OutboxWorkerTick::AlreadyDelivered
                } else {
                    OutboxWorkerTick::Delivered
                }
            }
            Ok(OutboxAcknowledgement::StaleClaim) => {
                self.signals.emit(OutboxWorkerSignal::AckPending);
                self.emit_backlog().await;
                OutboxWorkerTick::StaleClaim
            }
            Err(_) => {
                self.signals.emit(OutboxWorkerSignal::AckPending);
                self.emit_backlog().await;
                OutboxWorkerTick::AckPending
            }
        }
    }

    async fn record_delivery_failure(
        &self,
        claim: &ProfileOutboxClaim,
        error_code: ProfileOutboxErrorCode,
    ) -> OutboxWorkerTick {
        match self.outbox.record_failure(claim, error_code).await {
            Ok(OutboxFailure::Scheduled { attempt_count }) => {
                self.signals
                    .emit(OutboxWorkerSignal::RetryScheduled { attempt_count });
                self.emit_backlog().await;
                OutboxWorkerTick::RetryScheduled { attempt_count }
            }
            Ok(OutboxFailure::Exhausted { attempt_count }) => {
                self.signals
                    .emit(OutboxWorkerSignal::RetryExhausted { attempt_count });
                self.emit_backlog().await;
                OutboxWorkerTick::RetryExhausted { attempt_count }
            }
            Ok(OutboxFailure::AlreadyAcknowledged) => {
                self.signals.emit(OutboxWorkerSignal::DeliverySucceeded);
                self.emit_backlog().await;
                OutboxWorkerTick::AlreadyDelivered
            }
            Ok(OutboxFailure::StaleClaim) => {
                self.signals.emit(OutboxWorkerSignal::AckPending);
                self.emit_backlog().await;
                OutboxWorkerTick::StaleClaim
            }
            Err(_) => self.outbox_unavailable().await,
        }
    }

    async fn release_for_stop(&self, claim: &ProfileOutboxClaim) -> OutboxWorkerTick {
        match self.outbox.release(claim).await {
            Ok(OutboxRelease::Released | OutboxRelease::AlreadyAcknowledged) => {
                self.emit_backlog().await;
                OutboxWorkerTick::ReleasedForStop
            }
            Ok(OutboxRelease::StaleClaim) => {
                self.emit_backlog().await;
                OutboxWorkerTick::StaleClaim
            }
            Err(_) => self.outbox_unavailable().await,
        }
    }

    async fn outbox_unavailable(&self) -> OutboxWorkerTick {
        self.signals.emit(OutboxWorkerSignal::OutboxUnavailable);
        self.emit_backlog().await;
        OutboxWorkerTick::OutboxUnavailable
    }

    async fn emit_backlog(&self) {
        if let Ok(watermark) = self.outbox.eligible_backlog().await {
            self.emit_watermark(watermark);
        }
    }

    fn emit_watermark(&self, watermark: ProfileOutboxWatermark) {
        self.signals.emit(OutboxWorkerSignal::Backlog {
            eligible_count: watermark.eligible_count(),
            delayed_count: watermark.delayed_count(),
            exhausted_count: watermark.exhausted_count(),
        });
    }
}

fn map_envelope(
    envelope: &FirstLanguageSetAcceptedV1Envelope,
) -> Result<FirstLanguageSetAcceptedV1, ProfileOutboxErrorCode> {
    FirstLanguageSetAcceptedV1::try_from_versioned(
        envelope.event_type(),
        envelope.event_version(),
        envelope.language_set_version(),
        ProfileCompletionSourceEventId::from_bytes(envelope.event_id().as_bytes()),
        OnboardingLanguageSetId::from_bytes(envelope.language_set_id().as_bytes()),
        envelope.product_user_id(),
        envelope.occurred_at(),
        OperationId::from_bytes(envelope.operation_id().as_bytes()),
        OnboardingSessionId::from_bytes(envelope.onboarding_session_id().as_bytes()),
        ScreenDocumentId::from_bytes(envelope.document_id().as_bytes()),
        CorrelationId::from_bytes(envelope.correlation_id().as_bytes()),
    )
    .map_err(|_| closed_error_code(ERROR_DELIVERY_INVALID))
}

fn delivery_error_code(error: DeliverProfileEventError) -> ProfileOutboxErrorCode {
    let code = match error {
        DeliverProfileEventError::Unavailable => ERROR_DELIVERY_UNAVAILABLE,
        DeliverProfileEventError::Conflict => ERROR_DELIVERY_CONFLICT,
        DeliverProfileEventError::InvalidInput => ERROR_DELIVERY_INVALID,
        DeliverProfileEventError::CorruptStoredState => ERROR_CORRUPT_PROJECTION,
    };
    closed_error_code(code)
}

fn closed_error_code(code: &'static str) -> ProfileOutboxErrorCode {
    ProfileOutboxErrorCode::new(code.to_owned())
        .expect("closed outbox worker error codes stay within the bounded alphabet")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use async_trait::async_trait;
    use language_profile::application::authorize_profile_operation::{
        OnboardingSessionId as ProfileOnboardingSessionId, ProfileCorrelationId,
        ProfileOperationId, ScreenDocumentId as ProfileScreenDocumentId,
    };
    use language_profile::application::profile_outbox::{
        ProfileOutboxClaimBounds, ProfileOutboxStore, ProfileOutboxStoreError,
    };
    use language_profile::application::read_language_profile::LanguageSetId as ProfileLanguageSetId;
    use language_profile::application::{
        ClaimedFirstLanguageSetAcceptedV1, DEFAULT_CLAIM_LEASE_MICROS,
        DEFAULT_MAX_DELIVERY_ATTEMPTS, FIRST_LANGUAGE_SET_ACCEPTED_V1, ProfileOutboxEventId,
    };
    use onboarding::application::{
        CompletionProjectionRepository, CompletionProjectionRepositoryError,
        PersistCompletionProjectionOutcome,
    };
    use shared_kernel::{ProductUserId, ServerInstant};

    use super::*;

    const NOW_MICROS: i64 = 1_800_000_000_000_000;

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn envelope() -> FirstLanguageSetAcceptedV1Envelope {
        FirstLanguageSetAcceptedV1Envelope::new(
            ProfileOutboxEventId::from_bytes(uuid_bytes(0x11)),
            ProfileLanguageSetId::from_bytes(uuid_bytes(0x12)),
            ProductUserId::from_bytes(uuid_bytes(0x13)),
            ServerInstant::from_unix_micros(NOW_MICROS),
            ProfileOperationId::from_bytes(uuid_bytes(0x14)),
            ProfileOnboardingSessionId::from_bytes(uuid_bytes(0x15)),
            ProfileScreenDocumentId::from_bytes(uuid_bytes(0x16)),
            ProfileCorrelationId::from_bytes(uuid_bytes(0x17)),
            0,
        )
    }

    fn claimed() -> ClaimedFirstLanguageSetAcceptedV1 {
        let accepted = envelope();
        let claim = ProfileOutboxClaim::from_stored(
            accepted.event_id(),
            "2026-09-08 00:00:30+00".to_owned(),
        )
        .expect("claim");
        ClaimedFirstLanguageSetAcceptedV1::from_claimed(accepted, claim).expect("claimed")
    }

    #[derive(Clone)]
    struct RecordingSignals {
        events: Arc<Mutex<Vec<OutboxWorkerSignal>>>,
    }

    impl RecordingSignals {
        fn new() -> Self {
            Self {
                events: Arc::new(Mutex::new(Vec::new())),
            }
        }

        fn snapshot(&self) -> Vec<OutboxWorkerSignal> {
            self.events.lock().expect("signals").clone()
        }
    }

    impl OutboxWorkerSignals for RecordingSignals {
        fn emit(&self, signal: OutboxWorkerSignal) {
            self.events.lock().expect("signals").push(signal);
        }
    }

    #[derive(Clone)]
    struct FakeOutboxStore {
        claims: Arc<Mutex<Vec<ClaimedFirstLanguageSetAcceptedV1>>>,
        ack: Arc<Mutex<Vec<ProfileOutboxEventId>>>,
        releases: Arc<Mutex<Vec<ProfileOutboxEventId>>>,
        failures: Arc<Mutex<Vec<(ProfileOutboxEventId, String)>>>,
        claim_error: Arc<Mutex<Option<ProfileOutboxStoreError>>>,
        ack_result: Arc<Mutex<Result<OutboxAcknowledgement, ProfileOutboxStoreError>>>,
        release_result: Arc<Mutex<Result<OutboxRelease, ProfileOutboxStoreError>>>,
        failure_result: Arc<Mutex<Result<OutboxFailure, ProfileOutboxStoreError>>>,
        watermark: Arc<Mutex<ProfileOutboxWatermark>>,
        stop_on_claim: Option<OutboxWorkerStop>,
    }

    impl FakeOutboxStore {
        fn new() -> Self {
            Self {
                claims: Arc::new(Mutex::new(vec![claimed()])),
                ack: Arc::new(Mutex::new(Vec::new())),
                releases: Arc::new(Mutex::new(Vec::new())),
                failures: Arc::new(Mutex::new(Vec::new())),
                claim_error: Arc::new(Mutex::new(None)),
                ack_result: Arc::new(Mutex::new(Ok(OutboxAcknowledgement::Acknowledged))),
                release_result: Arc::new(Mutex::new(Ok(OutboxRelease::Released))),
                failure_result: Arc::new(Mutex::new(Ok(OutboxFailure::Scheduled {
                    attempt_count: 1,
                }))),
                watermark: Arc::new(Mutex::new(ProfileOutboxWatermark::new(
                    1,
                    0,
                    0,
                    Some(ServerInstant::from_unix_micros(NOW_MICROS)),
                ))),
                stop_on_claim: None,
            }
        }
    }

    #[async_trait]
    impl ProfileOutboxStore for FakeOutboxStore {
        async fn claim_available(
            &self,
            _bounds: ProfileOutboxClaimBounds,
        ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError> {
            if let Some(stop) = &self.stop_on_claim {
                stop.request_stop();
            }
            if let Some(error) = *self.claim_error.lock().expect("claim error") {
                return Err(error);
            }
            Ok(self.claims.lock().expect("claims").pop())
        }

        async fn acknowledge(
            &self,
            claim: &ProfileOutboxClaim,
        ) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
            self.ack.lock().expect("ack").push(claim.event_id());
            *self.ack_result.lock().expect("ack result")
        }

        async fn release(
            &self,
            claim: &ProfileOutboxClaim,
        ) -> Result<OutboxRelease, ProfileOutboxStoreError> {
            self.releases
                .lock()
                .expect("releases")
                .push(claim.event_id());
            *self.release_result.lock().expect("release result")
        }

        async fn record_failure(
            &self,
            claim: &ProfileOutboxClaim,
            error_code: &ProfileOutboxErrorCode,
            _max_delivery_attempts: i32,
        ) -> Result<OutboxFailure, ProfileOutboxStoreError> {
            self.failures
                .lock()
                .expect("failures")
                .push((claim.event_id(), error_code.as_str().to_owned()));
            *self.failure_result.lock().expect("failure result")
        }

        async fn watermark(
            &self,
            _max_delivery_attempts: i32,
        ) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
            Ok(*self.watermark.lock().expect("watermark"))
        }
    }

    #[derive(Clone)]
    struct FakeDelivery {
        persist_calls: Arc<Mutex<u32>>,
        persist_error: Arc<Mutex<Option<CompletionProjectionRepositoryError>>>,
        by_language_set: Arc<Mutex<HashMap<[u8; 16], [u8; 16]>>>,
    }

    impl FakeDelivery {
        fn new() -> Self {
            Self {
                persist_calls: Arc::new(Mutex::new(0)),
                persist_error: Arc::new(Mutex::new(None)),
                by_language_set: Arc::new(Mutex::new(HashMap::new())),
            }
        }
    }

    #[async_trait]
    impl CompletionProjectionRepository for FakeDelivery {
        async fn persist_accepted_first_language_set(
            &self,
            event: &FirstLanguageSetAcceptedV1,
        ) -> Result<PersistCompletionProjectionOutcome, CompletionProjectionRepositoryError>
        {
            *self.persist_calls.lock().expect("persist calls") += 1;
            if let Some(error) = *self.persist_error.lock().expect("persist error") {
                return Err(error);
            }
            let language_set = event.language_set_id().as_bytes();
            let source_event = event.event_id().as_bytes();
            let mut sets = self.by_language_set.lock().expect("language-set map");
            if sets.contains_key(&language_set) {
                return Ok(PersistCompletionProjectionOutcome::AlreadyPresent);
            }
            sets.insert(language_set, source_event);
            Ok(PersistCompletionProjectionOutcome::Inserted)
        }
    }

    fn outbox_service(store: FakeOutboxStore) -> (ProfileOutbox, FakeOutboxStore) {
        let cloned = store.clone();
        let outbox = ProfileOutbox::new(
            Arc::new(store),
            DEFAULT_MAX_DELIVERY_ATTEMPTS,
            DEFAULT_CLAIM_LEASE_MICROS,
        )
        .expect("outbox");
        (outbox, cloned)
    }

    fn worker_bundle(
        store: FakeOutboxStore,
        delivery: FakeDelivery,
        signals: RecordingSignals,
    ) -> (
        OutboxWorker,
        FakeOutboxStore,
        FakeDelivery,
        RecordingSignals,
    ) {
        let (outbox, store) = outbox_service(store);
        let delivery_clone = delivery.clone();
        let signals_clone = signals.clone();
        let worker = OutboxWorker::new(
            outbox,
            DeliverProfileEvent::new(Arc::new(delivery)),
            Arc::new(signals),
            Duration::ZERO,
        );
        (worker, store, delivery_clone, signals_clone)
    }

    #[test]
    fn worker_source_does_not_query_private_tables_or_drivers() {
        let source = include_str!("outbox_worker.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source");
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("SELECT"));
        assert!(!production.contains("INSERT"));
        assert!(!production.contains("UPDATE"));
        assert!(!production.contains("FOR UPDATE"));
        assert!(!production.contains("SKIP LOCKED"));
        assert!(!production.contains("language_profile.profile_outbox"));
        assert!(!production.contains("language_profile."));
        assert!(!production.contains("onboarding."));
        assert!(!production.contains("infrastructure"));
    }

    #[test]
    fn map_envelope_copies_identifier_bytes_without_language_values() {
        let accepted = envelope();
        let mapped = map_envelope(&accepted).expect("map");
        assert_eq!(mapped.event_type(), FIRST_LANGUAGE_SET_ACCEPTED_V1);
        assert_eq!(mapped.event_id().as_bytes(), accepted.event_id().as_bytes());
        assert_eq!(
            mapped.language_set_id().as_bytes(),
            accepted.language_set_id().as_bytes()
        );
        assert_eq!(mapped.product_user_id(), accepted.product_user_id());
        let rendered = format!("{mapped:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("11111111"));
    }

    #[tokio::test]
    async fn tick_claims_delivers_and_acknowledges_through_public_ports() {
        let signals = RecordingSignals::new();
        let (worker, store, delivery, signals) =
            worker_bundle(FakeOutboxStore::new(), FakeDelivery::new(), signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 1);
        assert_eq!(
            store.ack.lock().expect("ack").as_slice(),
            [envelope().event_id()]
        );
        assert!(store.failures.lock().expect("failures").is_empty());
        assert!(store.releases.lock().expect("releases").is_empty());
        let emitted = signals.snapshot();
        assert!(emitted.contains(&OutboxWorkerSignal::DeliverySucceeded));
        assert!(emitted.contains(&OutboxWorkerSignal::Backlog {
            eligible_count: 1,
            delayed_count: 0,
            exhausted_count: 0,
        }));
        let rendered = format!("{emitted:?}");
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("2026-09-08"));
    }

    #[tokio::test]
    async fn tick_idle_emits_bounded_backlog_without_delivery() {
        let mut store = FakeOutboxStore::new();
        store.claims = Arc::new(Mutex::new(Vec::new()));
        *store.watermark.lock().expect("watermark") = ProfileOutboxWatermark::new(0, 2, 1, None);
        let signals = RecordingSignals::new();
        let (worker, store, delivery, signals) = worker_bundle(store, FakeDelivery::new(), signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Idle);
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 0);
        assert!(store.ack.lock().expect("ack").is_empty());
        assert_eq!(
            signals.snapshot(),
            vec![
                OutboxWorkerSignal::ClaimIdle,
                OutboxWorkerSignal::Backlog {
                    eligible_count: 0,
                    delayed_count: 2,
                    exhausted_count: 1,
                },
            ]
        );
    }

    #[tokio::test]
    async fn tick_records_bounded_failure_and_retry_signal_when_delivery_is_unavailable() {
        let delivery = FakeDelivery::new();
        *delivery.persist_error.lock().expect("persist error") =
            Some(CompletionProjectionRepositoryError::Unavailable);
        let signals = RecordingSignals::new();
        let (worker, store, _, signals) = worker_bundle(FakeOutboxStore::new(), delivery, signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(
            worker.tick(&stop).await,
            OutboxWorkerTick::RetryScheduled { attempt_count: 1 }
        );
        assert_eq!(
            store.failures.lock().expect("failures").as_slice(),
            [(envelope().event_id(), ERROR_DELIVERY_UNAVAILABLE.to_owned())]
        );
        assert!(store.ack.lock().expect("ack").is_empty());
        assert!(
            signals
                .snapshot()
                .contains(&OutboxWorkerSignal::RetryScheduled { attempt_count: 1 })
        );
    }

    #[tokio::test]
    async fn tick_treats_duplicate_delivery_as_success_and_acknowledges() {
        let delivery = FakeDelivery::new();
        delivery
            .by_language_set
            .lock()
            .expect("language-set map")
            .insert(uuid_bytes(0x12), uuid_bytes(0x11));
        let signals = RecordingSignals::new();
        let (worker, store, delivery, _) = worker_bundle(FakeOutboxStore::new(), delivery, signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::AlreadyDelivered);
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 1);
        assert_eq!(store.ack.lock().expect("ack").len(), 1);
        assert!(store.failures.lock().expect("failures").is_empty());
    }

    #[tokio::test]
    async fn tick_releases_claimed_work_when_stop_is_requested_after_claim() {
        let stop = OutboxWorkerStop::new();
        let mut store = FakeOutboxStore::new();
        store.stop_on_claim = Some(stop.clone());
        let signals = RecordingSignals::new();
        let (worker, store, delivery, _) = worker_bundle(store, FakeDelivery::new(), signals);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::ReleasedForStop);
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 0);
        assert_eq!(store.releases.lock().expect("releases").len(), 1);
        assert!(store.ack.lock().expect("ack").is_empty());
        assert!(store.failures.lock().expect("failures").is_empty());
    }

    #[tokio::test]
    async fn tick_does_not_record_failure_when_acknowledgement_is_unavailable() {
        let store = FakeOutboxStore::new();
        *store.ack_result.lock().expect("ack result") = Err(ProfileOutboxStoreError::Unavailable);
        let signals = RecordingSignals::new();
        let (worker, store, delivery, signals) = worker_bundle(store, FakeDelivery::new(), signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::AckPending);
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 1);
        assert!(store.failures.lock().expect("failures").is_empty());
        assert!(signals.snapshot().contains(&OutboxWorkerSignal::AckPending));
    }

    #[tokio::test]
    async fn tick_emits_exhausted_retry_signal() {
        let store = FakeOutboxStore::new();
        *store.failure_result.lock().expect("failure result") =
            Ok(OutboxFailure::Exhausted { attempt_count: 10 });
        let delivery = FakeDelivery::new();
        *delivery.persist_error.lock().expect("persist error") =
            Some(CompletionProjectionRepositoryError::Conflict);
        let signals = RecordingSignals::new();
        let (worker, _, _, signals) = worker_bundle(store, delivery, signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(
            worker.tick(&stop).await,
            OutboxWorkerTick::RetryExhausted { attempt_count: 10 }
        );
        assert!(
            signals
                .snapshot()
                .contains(&OutboxWorkerSignal::RetryExhausted { attempt_count: 10 })
        );
    }

    #[tokio::test]
    async fn run_until_stopped_returns_immediately_when_stop_is_already_requested() {
        let signals = RecordingSignals::new();
        let (worker, store, delivery, _) =
            worker_bundle(FakeOutboxStore::new(), FakeDelivery::new(), signals);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        stop.request_stop();
        worker.run_until_stopped(&stop).await;
        assert_eq!(*delivery.persist_calls.lock().expect("persist"), 1);
        assert_eq!(store.ack.lock().expect("ack").len(), 1);
        assert!(store.claims.lock().expect("claims").is_empty());
    }

    #[test]
    fn registry_construction_still_starts_no_tasks() {
        let registry = crate::workers::WorkerRegistry::new();
        assert!(registry.starts_no_tasks());
        assert!(registry.is_empty());
    }
}
