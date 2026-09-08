//! Public language_profile outbox application surface (ADR-0001, ADR-0002, RISK-017).
//!
//! Cross-module workers claim versioned `FirstLanguageSetAcceptedV1` envelopes together with
//! an opaque claim receipt. Acknowledge, release, and bounded failure require that receipt so
//! a stale or unclaimed caller cannot alter delivery state. Eligible backlog and watermark
//! observations are returned through the same port. Durable locking, lease matching, and
//! retry scheduling remain on the persistence adapter; this layer stays free of driver types
//! and selected language values.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

use super::authorize_profile_operation::{
    OnboardingSessionId, ProfileCorrelationId, ProfileOperationId, ScreenDocumentId,
};
use super::read_language_profile::LanguageSetId;

/// Closed event type emitted for the first accepted `LanguageSet`.
pub const FIRST_LANGUAGE_SET_ACCEPTED_V1: &str = "FirstLanguageSetAcceptedV1";

/// Default bound on durable delivery attempts for one outbox event.
pub const DEFAULT_MAX_DELIVERY_ATTEMPTS: i32 = 10;

/// Default claim lease so a crashed worker cannot hold an event indefinitely.
pub const DEFAULT_CLAIM_LEASE_MICROS: i64 = 30 * 1_000_000;

const MAX_ERROR_CODE_CHARS: usize = 64;
const EVENT_VERSION: i32 = 1;
const FIRST_LANGUAGE_SET_VERSION: u32 = 1;

/// Opaque identity of one persisted profile-outbox event.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProfileOutboxEventId([u8; 16]);

impl ProfileOutboxEventId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ProfileOutboxEventId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProfileOutboxEventId(REDACTED)")
    }
}

/// Opaque receipt for one successful `claim_available` lease.
///
/// Completion actions compare this receipt atomically against the stored lease generation.
/// The lease value is not a public protocol field.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileOutboxClaim {
    event_id: ProfileOutboxEventId,
    lease_until: Box<str>,
}

impl ProfileOutboxClaim {
    /// Build a claim receipt from adapter-owned lease material.
    ///
    /// Production workers receive receipts only from [`ProfileOutbox::claim_available`].
    /// In-memory adapters and composition tests may construct receipts here. The lease
    /// string is not an HTTP or metric field.
    pub fn from_stored(
        event_id: ProfileOutboxEventId,
        lease_until: String,
    ) -> Result<Self, ProfileOutboxStoreError> {
        if lease_until.is_empty() || lease_until.chars().any(char::is_control) {
            return Err(ProfileOutboxStoreError::CorruptStoredState);
        }
        Ok(Self {
            event_id,
            lease_until: lease_until.into_boxed_str(),
        })
    }

    #[must_use]
    pub const fn event_id(&self) -> ProfileOutboxEventId {
        self.event_id
    }

    #[must_use]
    pub(crate) fn lease_until(&self) -> &str {
        &self.lease_until
    }
}

impl fmt::Debug for ProfileOutboxClaim {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProfileOutboxClaim(REDACTED)")
    }
}

/// Bounded delivery-failure code persisted as worker state. Never a payload or owner id.
#[derive(Clone, PartialEq, Eq)]
pub struct ProfileOutboxErrorCode(Box<str>);

impl ProfileOutboxErrorCode {
    pub fn new(value: String) -> Result<Self, ProfileOutboxError> {
        if value.is_empty()
            || value.chars().count() > MAX_ERROR_CODE_CHARS
            || value.chars().any(char::is_control)
        {
            return Err(ProfileOutboxError::InvalidInput);
        }
        Ok(Self(value.into_boxed_str()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ProfileOutboxErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProfileOutboxErrorCode(BOUNDED)")
    }
}

/// Versioned internal event consumed by onboarding. Selected language values cannot appear.
#[derive(Clone, PartialEq, Eq)]
pub struct FirstLanguageSetAcceptedV1Envelope {
    event_id: ProfileOutboxEventId,
    language_set_id: LanguageSetId,
    product_user_id: ProductUserId,
    occurred_at: ServerInstant,
    operation_id: ProfileOperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    correlation_id: ProfileCorrelationId,
    attempt_count: i32,
}

impl FirstLanguageSetAcceptedV1Envelope {
    #[must_use]
    #[allow(
        clippy::too_many_arguments,
        reason = "envelope carries the closed FirstLanguageSetAcceptedV1 identifier set"
    )]
    pub fn new(
        event_id: ProfileOutboxEventId,
        language_set_id: LanguageSetId,
        product_user_id: ProductUserId,
        occurred_at: ServerInstant,
        operation_id: ProfileOperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        correlation_id: ProfileCorrelationId,
        attempt_count: i32,
    ) -> Self {
        Self {
            event_id,
            language_set_id,
            product_user_id,
            occurred_at,
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
            attempt_count,
        }
    }

    #[must_use]
    pub const fn event_id(&self) -> ProfileOutboxEventId {
        self.event_id
    }

    #[must_use]
    pub const fn event_type(&self) -> &'static str {
        FIRST_LANGUAGE_SET_ACCEPTED_V1
    }

    #[must_use]
    pub const fn event_version(&self) -> i32 {
        EVENT_VERSION
    }

    #[must_use]
    pub const fn language_set_id(&self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn language_set_version(&self) -> u32 {
        FIRST_LANGUAGE_SET_VERSION
    }

    #[must_use]
    pub const fn product_user_id(&self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn occurred_at(&self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub const fn operation_id(&self) -> ProfileOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(&self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(&self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(&self) -> ProfileCorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn attempt_count(&self) -> i32 {
        self.attempt_count
    }
}

impl fmt::Debug for FirstLanguageSetAcceptedV1Envelope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirstLanguageSetAcceptedV1Envelope")
            .field("event_type", &FIRST_LANGUAGE_SET_ACCEPTED_V1)
            .field("event_version", &EVENT_VERSION)
            .field("language_set_version", &FIRST_LANGUAGE_SET_VERSION)
            .field("attempt_count", &self.attempt_count)
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// Versioned envelope plus the opaque receipt required to complete that claim.
#[derive(Clone, PartialEq, Eq)]
pub struct ClaimedFirstLanguageSetAcceptedV1 {
    envelope: FirstLanguageSetAcceptedV1Envelope,
    claim: ProfileOutboxClaim,
}

impl ClaimedFirstLanguageSetAcceptedV1 {
    /// Pair a versioned envelope with the opaque receipt for that claim.
    ///
    /// Production workers receive this value only from [`ProfileOutbox::claim_available`].
    /// In-memory [`ProfileOutboxStore`] adapters may construct it for composition tests.
    pub fn from_claimed(
        envelope: FirstLanguageSetAcceptedV1Envelope,
        claim: ProfileOutboxClaim,
    ) -> Result<Self, ProfileOutboxStoreError> {
        if claim.event_id() != envelope.event_id() {
            return Err(ProfileOutboxStoreError::CorruptStoredState);
        }
        Ok(Self { envelope, claim })
    }

    #[must_use]
    pub const fn envelope(&self) -> &FirstLanguageSetAcceptedV1Envelope {
        &self.envelope
    }

    #[must_use]
    pub fn claim(&self) -> &ProfileOutboxClaim {
        &self.claim
    }
}

impl fmt::Debug for ClaimedFirstLanguageSetAcceptedV1 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ClaimedFirstLanguageSetAcceptedV1")
            .field("envelope", &self.envelope)
            .field("claim", &self.claim)
            .finish()
    }
}

/// Eligible unconsumed outbox work plus the oldest pending occurrence watermark.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileOutboxWatermark {
    eligible_count: u64,
    delayed_count: u64,
    exhausted_count: u64,
    oldest_eligible_occurred_at: Option<ServerInstant>,
}

impl ProfileOutboxWatermark {
    #[must_use]
    pub const fn new(
        eligible_count: u64,
        delayed_count: u64,
        exhausted_count: u64,
        oldest_eligible_occurred_at: Option<ServerInstant>,
    ) -> Self {
        Self {
            eligible_count,
            delayed_count,
            exhausted_count,
            oldest_eligible_occurred_at,
        }
    }

    /// Unconsumed events still inside the delivery-attempt bound, including delayed retries.
    #[must_use]
    pub const fn eligible_count(self) -> u64 {
        self.eligible_count
    }

    /// Eligible events whose next attempt is not yet available.
    #[must_use]
    pub const fn delayed_count(self) -> u64 {
        self.delayed_count
    }

    /// Unconsumed events that exhausted the delivery-attempt bound.
    #[must_use]
    pub const fn exhausted_count(self) -> u64 {
        self.exhausted_count
    }

    #[must_use]
    pub const fn oldest_eligible_occurred_at(self) -> Option<ServerInstant> {
        self.oldest_eligible_occurred_at
    }
}

impl fmt::Debug for ProfileOutboxWatermark {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProfileOutboxWatermark")
            .field("eligible_count", &self.eligible_count)
            .field("delayed_count", &self.delayed_count)
            .field("exhausted_count", &self.exhausted_count)
            .field(
                "oldest_eligible_occurred_at",
                &self.oldest_eligible_occurred_at,
            )
            .finish()
    }
}

/// Idempotent acknowledgement of one claimed event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxAcknowledgement {
    Acknowledged,
    AlreadyAcknowledged,
    StaleClaim,
}

/// Release of a claim so the event is immediately eligible again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxRelease {
    Released,
    AlreadyAcknowledged,
    StaleClaim,
}

/// Bounded failure recorded against a claimed event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboxFailure {
    Scheduled { attempt_count: i32 },
    Exhausted { attempt_count: i32 },
    AlreadyAcknowledged,
    StaleClaim,
}

/// Persistence-port failures without event, owner, or payload details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileOutboxStoreError {
    #[error("profile outbox event was not found")]
    NotFound,
    #[error("profile outbox store is unavailable")]
    Unavailable,
    #[error("stored profile outbox state is invalid")]
    CorruptStoredState,
}

/// Public application failures mapped for composition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileOutboxError {
    #[error("profile outbox configuration is invalid")]
    InvalidConfiguration,
    #[error("profile outbox input is invalid")]
    InvalidInput,
    #[error("profile outbox event was not found")]
    NotFound,
    #[error("profile outbox is unavailable")]
    Unavailable,
    #[error("stored profile outbox state is invalid")]
    CorruptStoredState,
}

/// Claim lease and retry bound supplied to the persistence adapter.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileOutboxClaimBounds {
    max_delivery_attempts: i32,
    claim_lease_micros: i64,
}

impl ProfileOutboxClaimBounds {
    #[must_use]
    pub const fn max_delivery_attempts(self) -> i32 {
        self.max_delivery_attempts
    }

    #[must_use]
    pub const fn claim_lease_micros(self) -> i64 {
        self.claim_lease_micros
    }
}

impl fmt::Debug for ProfileOutboxClaimBounds {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProfileOutboxClaimBounds")
            .field("max_delivery_attempts", &self.max_delivery_attempts)
            .field("claim_lease_micros", &self.claim_lease_micros)
            .finish()
    }
}

/// Application-owned persistence port for the public outbox protocol.
#[async_trait]
pub trait ProfileOutboxStore: Send + Sync {
    async fn claim_available(
        &self,
        bounds: ProfileOutboxClaimBounds,
    ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError>;

    async fn acknowledge(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError>;

    async fn release(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxRelease, ProfileOutboxStoreError>;

    async fn record_failure(
        &self,
        claim: &ProfileOutboxClaim,
        error_code: &ProfileOutboxErrorCode,
        max_delivery_attempts: i32,
    ) -> Result<OutboxFailure, ProfileOutboxStoreError>;

    async fn watermark(
        &self,
        max_delivery_attempts: i32,
    ) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError>;
}

/// Public language_profile outbox operations used by composition workers.
#[derive(Clone)]
pub struct ProfileOutbox {
    store: Arc<dyn ProfileOutboxStore>,
    bounds: ProfileOutboxClaimBounds,
}

impl ProfileOutbox {
    /// Build the public surface. Attempt and lease bounds must be strictly positive.
    pub fn new(
        store: Arc<dyn ProfileOutboxStore>,
        max_delivery_attempts: i32,
        claim_lease_micros: i64,
    ) -> Result<Self, ProfileOutboxError> {
        if max_delivery_attempts <= 0 || claim_lease_micros <= 0 {
            return Err(ProfileOutboxError::InvalidConfiguration);
        }
        Ok(Self {
            store,
            bounds: ProfileOutboxClaimBounds {
                max_delivery_attempts,
                claim_lease_micros,
            },
        })
    }

    /// Claim the next available `FirstLanguageSetAcceptedV1` event, if any.
    pub async fn claim_available(
        &self,
    ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxError> {
        self.store
            .claim_available(self.bounds)
            .await
            .map_err(map_store_error)
    }

    /// Mark successful delivery. Repeating the acknowledgement for the same claim is a no-op.
    /// A stale or never-held claim does not mutate delivery state.
    pub async fn acknowledge(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxAcknowledgement, ProfileOutboxError> {
        self.store.acknowledge(claim).await.map_err(map_store_error)
    }

    /// Release a claim without recording failure so the event is immediately retryable.
    pub async fn release(
        &self,
        claim: &ProfileOutboxClaim,
    ) -> Result<OutboxRelease, ProfileOutboxError> {
        self.store.release(claim).await.map_err(map_store_error)
    }

    /// Record a bounded delivery failure and schedule retry, or mark the event exhausted.
    pub async fn record_failure(
        &self,
        claim: &ProfileOutboxClaim,
        error_code: ProfileOutboxErrorCode,
    ) -> Result<OutboxFailure, ProfileOutboxError> {
        self.store
            .record_failure(claim, &error_code, self.bounds.max_delivery_attempts)
            .await
            .map_err(map_store_error)
    }

    /// Eligible unconsumed backlog and the oldest pending occurrence watermark.
    pub async fn eligible_backlog(&self) -> Result<ProfileOutboxWatermark, ProfileOutboxError> {
        self.store
            .watermark(self.bounds.max_delivery_attempts)
            .await
            .map_err(map_store_error)
    }
}

fn map_store_error(error: ProfileOutboxStoreError) -> ProfileOutboxError {
    match error {
        ProfileOutboxStoreError::NotFound => ProfileOutboxError::NotFound,
        ProfileOutboxStoreError::Unavailable => ProfileOutboxError::Unavailable,
        ProfileOutboxStoreError::CorruptStoredState => ProfileOutboxError::CorruptStoredState,
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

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
            LanguageSetId::from_bytes(uuid_bytes(0x12)),
            ProductUserId::from_bytes(uuid_bytes(0x13)),
            ServerInstant::from_unix_micros(NOW_MICROS),
            ProfileOperationId::from_bytes(uuid_bytes(0x14)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x15)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x16)),
            ProfileCorrelationId::from_bytes(uuid_bytes(0x17)),
            0,
        )
    }

    fn claim() -> ProfileOutboxClaim {
        ProfileOutboxClaim::from_stored(envelope().event_id(), "2026-09-08 00:00:30+00".to_owned())
            .expect("claim")
    }

    fn claimed() -> ClaimedFirstLanguageSetAcceptedV1 {
        ClaimedFirstLanguageSetAcceptedV1::from_claimed(envelope(), claim()).expect("claimed")
    }

    #[derive(Clone)]
    struct FakeStore {
        claims: Arc<Mutex<Vec<ProfileOutboxClaimBounds>>>,
        ack: Arc<Mutex<Vec<ProfileOutboxClaim>>>,
        releases: Arc<Mutex<Vec<ProfileOutboxClaim>>>,
        failures: Arc<Mutex<Vec<(ProfileOutboxClaim, String, i32)>>>,
        watermarks: Arc<Mutex<Vec<i32>>>,
        claim_result: Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError>,
        ack_result: Result<OutboxAcknowledgement, ProfileOutboxStoreError>,
        release_result: Result<OutboxRelease, ProfileOutboxStoreError>,
        failure_result: Result<OutboxFailure, ProfileOutboxStoreError>,
        watermark_result: Result<ProfileOutboxWatermark, ProfileOutboxStoreError>,
    }

    impl FakeStore {
        fn new() -> Self {
            Self {
                claims: Arc::new(Mutex::new(Vec::new())),
                ack: Arc::new(Mutex::new(Vec::new())),
                releases: Arc::new(Mutex::new(Vec::new())),
                failures: Arc::new(Mutex::new(Vec::new())),
                watermarks: Arc::new(Mutex::new(Vec::new())),
                claim_result: Ok(Some(claimed())),
                ack_result: Ok(OutboxAcknowledgement::Acknowledged),
                release_result: Ok(OutboxRelease::Released),
                failure_result: Ok(OutboxFailure::Scheduled { attempt_count: 1 }),
                watermark_result: Ok(ProfileOutboxWatermark::new(
                    1,
                    0,
                    0,
                    Some(ServerInstant::from_unix_micros(NOW_MICROS)),
                )),
            }
        }
    }

    #[async_trait]
    impl ProfileOutboxStore for FakeStore {
        async fn claim_available(
            &self,
            bounds: ProfileOutboxClaimBounds,
        ) -> Result<Option<ClaimedFirstLanguageSetAcceptedV1>, ProfileOutboxStoreError> {
            self.claims.lock().expect("claims lock").push(bounds);
            self.claim_result.clone()
        }

        async fn acknowledge(
            &self,
            claim: &ProfileOutboxClaim,
        ) -> Result<OutboxAcknowledgement, ProfileOutboxStoreError> {
            self.ack.lock().expect("ack lock").push(claim.clone());
            self.ack_result
        }

        async fn release(
            &self,
            claim: &ProfileOutboxClaim,
        ) -> Result<OutboxRelease, ProfileOutboxStoreError> {
            self.releases
                .lock()
                .expect("release lock")
                .push(claim.clone());
            self.release_result
        }

        async fn record_failure(
            &self,
            claim: &ProfileOutboxClaim,
            error_code: &ProfileOutboxErrorCode,
            max_delivery_attempts: i32,
        ) -> Result<OutboxFailure, ProfileOutboxStoreError> {
            self.failures.lock().expect("failure lock").push((
                claim.clone(),
                error_code.as_str().to_owned(),
                max_delivery_attempts,
            ));
            self.failure_result
        }

        async fn watermark(
            &self,
            max_delivery_attempts: i32,
        ) -> Result<ProfileOutboxWatermark, ProfileOutboxStoreError> {
            self.watermarks
                .lock()
                .expect("watermark lock")
                .push(max_delivery_attempts);
            self.watermark_result
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory outbox future unexpectedly pending"),
        }
    }

    fn service(store: FakeStore) -> (ProfileOutbox, FakeStore) {
        let cloned = store.clone();
        let service = ProfileOutbox::new(
            Arc::new(store),
            DEFAULT_MAX_DELIVERY_ATTEMPTS,
            DEFAULT_CLAIM_LEASE_MICROS,
        )
        .expect("outbox service");
        (service, cloned)
    }

    #[test]
    fn new_rejects_non_positive_bounds() {
        let store = Arc::new(FakeStore::new());
        assert_eq!(
            ProfileOutbox::new(store.clone(), 0, DEFAULT_CLAIM_LEASE_MICROS).err(),
            Some(ProfileOutboxError::InvalidConfiguration)
        );
        assert_eq!(
            ProfileOutbox::new(store, DEFAULT_MAX_DELIVERY_ATTEMPTS, 0).err(),
            Some(ProfileOutboxError::InvalidConfiguration)
        );
    }

    #[test]
    fn claim_returns_versioned_envelope_without_leaking_identifiers_in_debug() {
        let (outbox, store) = service(FakeStore::new());
        let claimed = ready(outbox.claim_available())
            .expect("claim")
            .expect("available event");
        let envelope = claimed.envelope();
        assert_eq!(envelope.event_type(), FIRST_LANGUAGE_SET_ACCEPTED_V1);
        assert_eq!(envelope.event_version(), 1);
        assert_eq!(envelope.language_set_version(), 1);
        assert_eq!(claimed.claim().event_id(), envelope.event_id());
        assert_eq!(
            store.claims.lock().expect("claims lock").as_slice(),
            [ProfileOutboxClaimBounds {
                max_delivery_attempts: DEFAULT_MAX_DELIVERY_ATTEMPTS,
                claim_lease_micros: DEFAULT_CLAIM_LEASE_MICROS,
            }]
        );
        let rendered = format!("{claimed:?}");
        assert!(rendered.contains("FirstLanguageSetAcceptedV1"));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("11111111"));
        assert!(!rendered.contains("2026-09-08"));
        let event_debug = format!("{:?}", envelope.event_id());
        assert_eq!(event_debug, "ProfileOutboxEventId(REDACTED)");
        assert_eq!(
            format!("{:?}", claimed.claim()),
            "ProfileOutboxClaim(REDACTED)"
        );
    }

    #[test]
    fn acknowledge_release_and_failure_are_bounded_and_forwarded() {
        let (outbox, store) = service(FakeStore::new());
        let claim = claim();
        assert_eq!(
            ready(outbox.acknowledge(&claim)).expect("ack"),
            OutboxAcknowledgement::Acknowledged
        );
        assert_eq!(
            ready(outbox.release(&claim)).expect("release"),
            OutboxRelease::Released
        );
        let code = ProfileOutboxErrorCode::new("delivery_unavailable".to_owned()).expect("code");
        assert_eq!(
            ready(outbox.record_failure(&claim, code)).expect("fail"),
            OutboxFailure::Scheduled { attempt_count: 1 }
        );
        assert_eq!(
            store.ack.lock().expect("ack lock").as_slice(),
            std::slice::from_ref(&claim)
        );
        assert_eq!(
            store.releases.lock().expect("release lock").as_slice(),
            std::slice::from_ref(&claim)
        );
        assert_eq!(
            store.failures.lock().expect("failure lock").as_slice(),
            &[(
                claim.clone(),
                "delivery_unavailable".to_owned(),
                DEFAULT_MAX_DELIVERY_ATTEMPTS
            )]
        );
    }

    #[test]
    fn stale_claim_outcomes_are_forwarded_without_store_errors() {
        let mut store = FakeStore::new();
        store.ack_result = Ok(OutboxAcknowledgement::StaleClaim);
        store.release_result = Ok(OutboxRelease::StaleClaim);
        store.failure_result = Ok(OutboxFailure::StaleClaim);
        let (outbox, _) = service(store);
        let claim = claim();
        assert_eq!(
            ready(outbox.acknowledge(&claim)).expect("ack"),
            OutboxAcknowledgement::StaleClaim
        );
        assert_eq!(
            ready(outbox.release(&claim)).expect("release"),
            OutboxRelease::StaleClaim
        );
        let code = ProfileOutboxErrorCode::new("delivery_unavailable".to_owned()).expect("code");
        assert_eq!(
            ready(outbox.record_failure(&claim, code)).expect("fail"),
            OutboxFailure::StaleClaim
        );
    }

    #[test]
    fn eligible_backlog_exposes_watermark_counts() {
        let (outbox, store) = service(FakeStore::new());
        let watermark = ready(outbox.eligible_backlog()).expect("watermark");
        assert_eq!(watermark.eligible_count(), 1);
        assert_eq!(watermark.delayed_count(), 0);
        assert_eq!(watermark.exhausted_count(), 0);
        assert_eq!(
            watermark.oldest_eligible_occurred_at(),
            Some(ServerInstant::from_unix_micros(NOW_MICROS))
        );
        assert_eq!(
            store.watermarks.lock().expect("watermark lock").as_slice(),
            [DEFAULT_MAX_DELIVERY_ATTEMPTS]
        );
    }

    #[test]
    fn error_code_rejects_empty_oversized_and_control_characters() {
        assert_eq!(
            ProfileOutboxErrorCode::new(String::new()).err(),
            Some(ProfileOutboxError::InvalidInput)
        );
        assert_eq!(
            ProfileOutboxErrorCode::new("x".repeat(65)).err(),
            Some(ProfileOutboxError::InvalidInput)
        );
        assert_eq!(
            ProfileOutboxErrorCode::new("bad\ncode".to_owned()).err(),
            Some(ProfileOutboxError::InvalidInput)
        );
        assert!(ProfileOutboxErrorCode::new("x".repeat(64)).is_ok());
    }

    #[test]
    fn store_not_found_maps_to_public_not_found() {
        let mut store = FakeStore::new();
        store.ack_result = Err(ProfileOutboxStoreError::NotFound);
        let (outbox, _) = service(store);
        assert_eq!(
            ready(outbox.acknowledge(&claim())).err(),
            Some(ProfileOutboxError::NotFound)
        );
    }
}
