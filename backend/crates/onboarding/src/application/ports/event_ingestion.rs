//! Re-export of the event-ingestion persistence contract owned by
//! [`crate::application::ingest_onboarding_event`].

pub use crate::application::ingest_onboarding_event::{
    ClassifiedOnboardingEventPersist, CountedExposureTimingMode,
    IngestOnboardingEventPersistOutcome, OnboardingEventIngestionRepository,
    OnboardingEventIngestionRepositoryError, PersistedOnboardingEvent,
    PersistedOnboardingEventResult,
};
