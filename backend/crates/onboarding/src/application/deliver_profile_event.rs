//! Public onboarding consumer for versioned profile-outbox events (ADR-0001).
//!
//! `ConsumeProfileEvent` accepts `FirstLanguageSetAcceptedV1` through this application
//! port, idempotently inserts the completion projection keyed by `language_set_id`,
//! and returns a bounded delivery result. Duplicate delivery is harmless: the first
//! insert wins (DM-012). Completion remains authoritative even when analytics delivery
//! is delayed. Outcome derivation (completion versus abandonment exclusivity, exit not
//! an independent outcome) remains T174 / FR-EXP-017. This module does not import
//! `language_profile`, SQLx, or private schema names.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{ProductUserId, ServerInstant};
use thiserror::Error;

use crate::domain::screen_document::{
    CorrelationId, OnboardingSessionId, OperationId, ScreenDocumentId,
};

/// Closed event type consumed from the profile outbox.
pub const FIRST_LANGUAGE_SET_ACCEPTED_V1: &str = "FirstLanguageSetAcceptedV1";

const EVENT_VERSION: i32 = 1;
const FIRST_LANGUAGE_SET_VERSION: u32 = 1;

/// Opaque accepted-first LanguageSet identity copied from the versioned event.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct LanguageSetId([u8; 16]);

impl LanguageSetId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for LanguageSetId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("LanguageSetId(REDACTED)")
    }
}

/// Opaque consumed profile-outbox event identity (`source_event_id`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProfileCompletionSourceEventId([u8; 16]);

impl ProfileCompletionSourceEventId {
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    #[must_use]
    pub const fn as_bytes(self) -> [u8; 16] {
        self.0
    }
}

impl fmt::Debug for ProfileCompletionSourceEventId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProfileCompletionSourceEventId(REDACTED)")
    }
}

/// Versioned internal event accepted by the onboarding delivery port.
///
/// Identifiers are copied from the emitting module's public envelope. This type does
/// not invent `language_set_id` or `source_event_id`. Selected language values cannot
/// appear.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct FirstLanguageSetAcceptedV1 {
    event_id: ProfileCompletionSourceEventId,
    language_set_id: LanguageSetId,
    product_user_id: ProductUserId,
    occurred_at: ServerInstant,
    operation_id: OperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    correlation_id: CorrelationId,
}

impl FirstLanguageSetAcceptedV1 {
    /// Accept only the closed `FirstLanguageSetAcceptedV1` envelope.
    #[allow(
        clippy::too_many_arguments,
        reason = "versioned event carries the closed FirstLanguageSetAcceptedV1 identifier set"
    )]
    pub fn try_from_versioned(
        event_type: &str,
        event_version: i32,
        language_set_version: u32,
        event_id: ProfileCompletionSourceEventId,
        language_set_id: LanguageSetId,
        product_user_id: ProductUserId,
        occurred_at: ServerInstant,
        operation_id: OperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        correlation_id: CorrelationId,
    ) -> Result<Self, DeliverProfileEventError> {
        if event_type != FIRST_LANGUAGE_SET_ACCEPTED_V1
            || event_version != EVENT_VERSION
            || language_set_version != FIRST_LANGUAGE_SET_VERSION
        {
            return Err(DeliverProfileEventError::InvalidInput);
        }
        Ok(Self {
            event_id,
            language_set_id,
            product_user_id,
            occurred_at,
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
        })
    }

    #[must_use]
    pub const fn event_id(self) -> ProfileCompletionSourceEventId {
        self.event_id
    }

    #[must_use]
    pub const fn event_type(self) -> &'static str {
        FIRST_LANGUAGE_SET_ACCEPTED_V1
    }

    #[must_use]
    pub const fn event_version(self) -> i32 {
        EVENT_VERSION
    }

    #[must_use]
    pub const fn language_set_id(self) -> LanguageSetId {
        self.language_set_id
    }

    #[must_use]
    pub const fn language_set_version(self) -> u32 {
        FIRST_LANGUAGE_SET_VERSION
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn occurred_at(self) -> ServerInstant {
        self.occurred_at
    }

    #[must_use]
    pub const fn operation_id(self) -> OperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

impl fmt::Debug for FirstLanguageSetAcceptedV1 {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("FirstLanguageSetAcceptedV1")
            .field("event_type", &FIRST_LANGUAGE_SET_ACCEPTED_V1)
            .field("event_version", &EVENT_VERSION)
            .field("language_set_version", &FIRST_LANGUAGE_SET_VERSION)
            .field("identifiers", &"REDACTED")
            .finish()
    }
}

/// First insert versus `language_set_id` retry (ADR-0002, DM-012).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersistCompletionProjectionOutcome {
    Inserted,
    AlreadyPresent,
}

/// Bounded persistence failures. Variants never carry owner, event, or digest bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CompletionProjectionRepositoryError {
    #[error("onboarding completion-projection repository unavailable")]
    Unavailable,
    #[error("stored completion projection is invalid")]
    CorruptStoredState,
    #[error("onboarding completion-projection persistence conflict")]
    Conflict,
    #[error("onboarding completion-projection input is invalid")]
    InvalidInput,
}

/// Application-owned persistence port for the completion projection.
#[async_trait]
pub trait CompletionProjectionRepository: Send + Sync {
    async fn persist_accepted_first_language_set(
        &self,
        event: &FirstLanguageSetAcceptedV1,
    ) -> Result<PersistCompletionProjectionOutcome, CompletionProjectionRepositoryError>;
}

/// Bounded delivery result. Duplicate delivery is a successful no-op.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliverProfileEventOutcome {
    Created,
    AlreadyPresent,
}

/// Public application failures mapped for composition workers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DeliverProfileEventError {
    #[error("onboarding profile-event delivery input is invalid")]
    InvalidInput,
    #[error("onboarding profile-event delivery is unavailable")]
    Unavailable,
    #[error("onboarding profile-event delivery conflict")]
    Conflict,
    #[error("stored onboarding completion projection is invalid")]
    CorruptStoredState,
}

/// Idempotent onboarding consumer for `FirstLanguageSetAcceptedV1`.
#[derive(Clone)]
pub struct DeliverProfileEvent {
    projections: Arc<dyn CompletionProjectionRepository>,
}

impl DeliverProfileEvent {
    #[must_use]
    pub fn new(projections: Arc<dyn CompletionProjectionRepository>) -> Self {
        Self { projections }
    }

    /// Insert or replay the completion projection for one versioned profile event.
    #[must_use = "delivery success or failure must be handled"]
    pub async fn deliver(
        &self,
        event: FirstLanguageSetAcceptedV1,
    ) -> Result<DeliverProfileEventOutcome, DeliverProfileEventError> {
        match self
            .projections
            .persist_accepted_first_language_set(&event)
            .await
        {
            Ok(PersistCompletionProjectionOutcome::Inserted) => {
                Ok(DeliverProfileEventOutcome::Created)
            }
            Ok(PersistCompletionProjectionOutcome::AlreadyPresent) => {
                Ok(DeliverProfileEventOutcome::AlreadyPresent)
            }
            Err(error) => Err(map_repository_error(error)),
        }
    }
}

fn map_repository_error(error: CompletionProjectionRepositoryError) -> DeliverProfileEventError {
    match error {
        CompletionProjectionRepositoryError::Unavailable => DeliverProfileEventError::Unavailable,
        CompletionProjectionRepositoryError::CorruptStoredState => {
            DeliverProfileEventError::CorruptStoredState
        }
        CompletionProjectionRepositoryError::Conflict => DeliverProfileEventError::Conflict,
        CompletionProjectionRepositoryError::InvalidInput => DeliverProfileEventError::InvalidInput,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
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

    fn event() -> FirstLanguageSetAcceptedV1 {
        FirstLanguageSetAcceptedV1::try_from_versioned(
            FIRST_LANGUAGE_SET_ACCEPTED_V1,
            EVENT_VERSION,
            FIRST_LANGUAGE_SET_VERSION,
            ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x11)),
            LanguageSetId::from_bytes(uuid_bytes(0x12)),
            ProductUserId::from_bytes(uuid_bytes(0x13)),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OperationId::from_bytes(uuid_bytes(0x14)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x15)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x16)),
            CorrelationId::from_bytes(uuid_bytes(0x17)),
        )
        .expect("versioned event")
    }

    #[derive(Clone)]
    struct MemoryProjections {
        by_language_set: Arc<Mutex<HashMap<[u8; 16], [u8; 16]>>>,
        by_source_event: Arc<Mutex<HashMap<[u8; 16], [u8; 16]>>>,
        persist_calls: Arc<Mutex<u32>>,
        persist_error: Arc<Mutex<Option<CompletionProjectionRepositoryError>>>,
    }

    impl MemoryProjections {
        fn new() -> Self {
            Self {
                by_language_set: Arc::new(Mutex::new(HashMap::new())),
                by_source_event: Arc::new(Mutex::new(HashMap::new())),
                persist_calls: Arc::new(Mutex::new(0)),
                persist_error: Arc::new(Mutex::new(None)),
            }
        }
    }

    #[async_trait]
    impl CompletionProjectionRepository for MemoryProjections {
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
            {
                let sources = self.by_source_event.lock().expect("source map");
                if let Some(existing_language_set) = sources.get(&source_event)
                    && *existing_language_set != language_set
                {
                    return Err(CompletionProjectionRepositoryError::Conflict);
                }
            }
            let mut sets = self.by_language_set.lock().expect("language-set map");
            if sets.contains_key(&language_set) {
                return Ok(PersistCompletionProjectionOutcome::AlreadyPresent);
            }
            sets.insert(language_set, source_event);
            self.by_source_event
                .lock()
                .expect("source map")
                .insert(source_event, language_set);
            Ok(PersistCompletionProjectionOutcome::Inserted)
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory delivery future unexpectedly pending"),
        }
    }

    fn service(store: MemoryProjections) -> (DeliverProfileEvent, MemoryProjections) {
        let cloned = store.clone();
        (DeliverProfileEvent::new(Arc::new(store)), cloned)
    }

    #[test]
    fn try_from_versioned_rejects_unknown_event_type_and_version() {
        let accepted = event();
        assert_eq!(
            FirstLanguageSetAcceptedV1::try_from_versioned(
                "UnknownEventV1",
                EVENT_VERSION,
                FIRST_LANGUAGE_SET_VERSION,
                accepted.event_id(),
                accepted.language_set_id(),
                accepted.product_user_id(),
                accepted.occurred_at(),
                accepted.operation_id(),
                accepted.onboarding_session_id(),
                accepted.document_id(),
                accepted.correlation_id(),
            )
            .err(),
            Some(DeliverProfileEventError::InvalidInput)
        );
        assert_eq!(
            FirstLanguageSetAcceptedV1::try_from_versioned(
                FIRST_LANGUAGE_SET_ACCEPTED_V1,
                2,
                FIRST_LANGUAGE_SET_VERSION,
                accepted.event_id(),
                accepted.language_set_id(),
                accepted.product_user_id(),
                accepted.occurred_at(),
                accepted.operation_id(),
                accepted.onboarding_session_id(),
                accepted.document_id(),
                accepted.correlation_id(),
            )
            .err(),
            Some(DeliverProfileEventError::InvalidInput)
        );
        assert_eq!(
            FirstLanguageSetAcceptedV1::try_from_versioned(
                FIRST_LANGUAGE_SET_ACCEPTED_V1,
                EVENT_VERSION,
                2,
                accepted.event_id(),
                accepted.language_set_id(),
                accepted.product_user_id(),
                accepted.occurred_at(),
                accepted.operation_id(),
                accepted.onboarding_session_id(),
                accepted.document_id(),
                accepted.correlation_id(),
            )
            .err(),
            Some(DeliverProfileEventError::InvalidInput)
        );
    }

    #[test]
    fn deliver_creates_completion_projection_for_first_accepted_event() {
        let (delivery, store) = service(MemoryProjections::new());
        let accepted = event();
        assert_eq!(
            ready(delivery.deliver(accepted)).expect("deliver"),
            DeliverProfileEventOutcome::Created
        );
        assert_eq!(*store.persist_calls.lock().expect("persist calls"), 1);
        assert_eq!(
            store
                .by_language_set
                .lock()
                .expect("language-set map")
                .get(&accepted.language_set_id().as_bytes())
                .copied(),
            Some(accepted.event_id().as_bytes())
        );
        assert_eq!(accepted.event_type(), FIRST_LANGUAGE_SET_ACCEPTED_V1);
        assert_eq!(accepted.event_version(), 1);
        assert_eq!(accepted.language_set_version(), 1);
    }

    #[test]
    fn deliver_is_idempotent_for_duplicate_language_set() {
        let (delivery, store) = service(MemoryProjections::new());
        let accepted = event();
        assert_eq!(
            ready(delivery.deliver(accepted)).expect("first"),
            DeliverProfileEventOutcome::Created
        );
        assert_eq!(
            ready(delivery.deliver(accepted)).expect("retry"),
            DeliverProfileEventOutcome::AlreadyPresent
        );
        let retry_different_source = FirstLanguageSetAcceptedV1::try_from_versioned(
            FIRST_LANGUAGE_SET_ACCEPTED_V1,
            EVENT_VERSION,
            FIRST_LANGUAGE_SET_VERSION,
            ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x21)),
            accepted.language_set_id(),
            accepted.product_user_id(),
            accepted.occurred_at(),
            accepted.operation_id(),
            accepted.onboarding_session_id(),
            accepted.document_id(),
            accepted.correlation_id(),
        )
        .expect("retry event");
        assert_eq!(
            ready(delivery.deliver(retry_different_source)).expect("language-set retry"),
            DeliverProfileEventOutcome::AlreadyPresent
        );
        assert_eq!(*store.persist_calls.lock().expect("persist calls"), 3);
        assert_eq!(
            store
                .by_language_set
                .lock()
                .expect("language-set map")
                .len(),
            1
        );
    }

    #[test]
    fn deliver_maps_conflict_unavailable_and_corrupt_without_leaking_identifiers() {
        let mut store = MemoryProjections::new();
        store.persist_error = Arc::new(Mutex::new(Some(
            CompletionProjectionRepositoryError::Conflict,
        )));
        let (delivery, _) = service(store);
        assert_eq!(
            ready(delivery.deliver(event())).err(),
            Some(DeliverProfileEventError::Conflict)
        );

        let mut store = MemoryProjections::new();
        store.persist_error = Arc::new(Mutex::new(Some(
            CompletionProjectionRepositoryError::Unavailable,
        )));
        let (delivery, _) = service(store);
        assert_eq!(
            ready(delivery.deliver(event())).err(),
            Some(DeliverProfileEventError::Unavailable)
        );

        let mut store = MemoryProjections::new();
        store.persist_error = Arc::new(Mutex::new(Some(
            CompletionProjectionRepositoryError::CorruptStoredState,
        )));
        let (delivery, _) = service(store);
        assert_eq!(
            ready(delivery.deliver(event())).err(),
            Some(DeliverProfileEventError::CorruptStoredState)
        );

        let conflict = FirstLanguageSetAcceptedV1::try_from_versioned(
            FIRST_LANGUAGE_SET_ACCEPTED_V1,
            EVENT_VERSION,
            FIRST_LANGUAGE_SET_VERSION,
            ProfileCompletionSourceEventId::from_bytes(uuid_bytes(0x11)),
            LanguageSetId::from_bytes(uuid_bytes(0x99)),
            ProductUserId::from_bytes(uuid_bytes(0x13)),
            ServerInstant::from_unix_micros(NOW_MICROS),
            OperationId::from_bytes(uuid_bytes(0x14)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x15)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x16)),
            CorrelationId::from_bytes(uuid_bytes(0x17)),
        )
        .expect("conflicting event");
        let (delivery, store) = service(MemoryProjections::new());
        assert_eq!(
            ready(delivery.deliver(event())).expect("first"),
            DeliverProfileEventOutcome::Created
        );
        assert_eq!(
            ready(delivery.deliver(conflict)).err(),
            Some(DeliverProfileEventError::Conflict)
        );
        assert_eq!(
            store
                .by_language_set
                .lock()
                .expect("language-set map")
                .len(),
            1
        );

        let rendered = format!("{:?}", event());
        assert!(rendered.contains("FirstLanguageSetAcceptedV1"));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("11111111"));
        let error_text = format!(
            "{:?} {}",
            DeliverProfileEventError::Conflict,
            DeliverProfileEventError::Conflict
        );
        let lower = error_text.to_ascii_lowercase();
        assert!(!lower.contains("postgres"));
        assert!(!lower.contains("11111111"));
        assert_eq!(
            format!("{:?}", event().event_id()),
            "ProfileCompletionSourceEventId(REDACTED)"
        );
        assert_eq!(
            format!("{:?}", event().language_set_id()),
            "LanguageSetId(REDACTED)"
        );
    }
}
