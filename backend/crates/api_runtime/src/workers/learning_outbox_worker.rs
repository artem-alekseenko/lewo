//! Learning-outbox worker loop (LEWO-018-T054, research R8, ADR 0003 section 8).
//!
//! Delivers `LearningUnitCreatedV1`, `LearningUnitSenseConfirmedV1` and
//! `LearningUnitDeletedV1` to the sense references of `knowledge`: claim, apply, acknowledge. Delivery is at least once; `knowledge`
//! applies an event identity once. SQL and private tables stay in the owning modules.

use std::sync::Arc;
use std::time::Duration;

use knowledge::application::references::{
    InboundEventId, ReferencingUnitId, SenseReferenceStore, UnitChange, UnitEvent,
    UnitEventDelivery,
};
use knowledge::domain::sense::SenseId;
use learning::application::outbox::{ClaimedEvent, LearningOutbox, LearningUnitEvent};

use super::outbox_worker::{
    OutboxWorkerSignal, OutboxWorkerSignals, OutboxWorkerStop, OutboxWorkerTick,
};

const ERROR_DELIVERY_UNAVAILABLE: &str = "delivery_unavailable";

/// Poll loop over the public `learning` and `knowledge` ports. It shares the stop flag,
/// signals and tick outcomes of the profile-outbox worker.
pub struct LearningOutboxWorker {
    outbox: Arc<dyn LearningOutbox>,
    references: Arc<dyn SenseReferenceStore>,
    signals: Arc<dyn OutboxWorkerSignals>,
    idle_poll_interval: Duration,
}

impl LearningOutboxWorker {
    #[must_use]
    pub fn new(
        outbox: Arc<dyn LearningOutbox>,
        references: Arc<dyn SenseReferenceStore>,
        signals: Arc<dyn OutboxWorkerSignals>,
        idle_poll_interval: Duration,
    ) -> Self {
        Self {
            outbox,
            references,
            signals,
            idle_poll_interval,
        }
    }

    /// Drains available events until [`OutboxWorkerStop::request_stop`]. Waits after an
    /// idle or failed cycle. Does not spawn.
    pub async fn run_until_stopped(&self, stop: &OutboxWorkerStop) {
        while !stop.is_stop_requested() {
            match self.tick(stop).await {
                OutboxWorkerTick::Delivered | OutboxWorkerTick::AlreadyDelivered => {}
                _ => tokio::time::sleep(self.idle_poll_interval).await,
            }
        }
    }

    /// One claim, apply and acknowledge cycle.
    pub async fn tick(&self, stop: &OutboxWorkerStop) -> OutboxWorkerTick {
        if stop.is_stop_requested() {
            return OutboxWorkerTick::StoppedWithoutClaim;
        }
        let claimed = match self.outbox.claim().await {
            Ok(Some(claimed)) => claimed,
            Ok(None) => {
                self.signals.emit(OutboxWorkerSignal::ClaimIdle);
                return OutboxWorkerTick::Idle;
            }
            Err(_) => return self.outbox_unavailable(),
        };
        let event_id = claimed.event_id;
        let attempt_count = claimed.attempt_count;
        let Ok(delivery) = self.references.apply(&unit_event(claimed)).await else {
            // The claim has already scheduled the next attempt.
            if self
                .outbox
                .record_failure(event_id, ERROR_DELIVERY_UNAVAILABLE)
                .await
                .is_err()
            {
                return self.outbox_unavailable();
            }
            self.signals
                .emit(OutboxWorkerSignal::RetryScheduled { attempt_count });
            return OutboxWorkerTick::RetryScheduled { attempt_count };
        };
        if self.outbox.acknowledge(event_id).await.is_err() {
            self.signals.emit(OutboxWorkerSignal::AckPending);
            return OutboxWorkerTick::AckPending;
        }
        self.signals.emit(OutboxWorkerSignal::DeliverySucceeded);
        match delivery {
            UnitEventDelivery::Applied => OutboxWorkerTick::Delivered,
            UnitEventDelivery::AlreadyProcessed => OutboxWorkerTick::AlreadyDelivered,
        }
    }

    fn outbox_unavailable(&self) -> OutboxWorkerTick {
        self.signals.emit(OutboxWorkerSignal::OutboxUnavailable);
        OutboxWorkerTick::OutboxUnavailable
    }
}

/// The `knowledge` view of a `learning` event; identifiers keep their bytes.
fn unit_event(claimed: ClaimedEvent) -> UnitEvent {
    let (unit_id, change) = match claimed.event {
        LearningUnitEvent::Created(event) => (
            event.unit_id,
            UnitChange::Created {
                sense_ids: event
                    .sense_ids
                    .iter()
                    .map(|sense| SenseId::from_bytes(*sense.as_bytes()))
                    .collect(),
            },
        ),
        LearningUnitEvent::SenseConfirmed(event) => (
            event.unit_id,
            UnitChange::Confirmed {
                sense_id: SenseId::from_bytes(*event.sense_id.as_bytes()),
            },
        ),
        LearningUnitEvent::Deleted(event) => (event.unit_id, UnitChange::Deleted),
    };
    UnitEvent {
        event_id: InboundEventId(*claimed.event_id.as_bytes()),
        unit_id: ReferencingUnitId(*unit_id.as_bytes()),
        change,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, VecDeque};
    use std::sync::Mutex;

    use async_trait::async_trait;
    use knowledge::application::ports::store::KnowledgeStoreError;
    use learning::application::outbox::{
        LearningUnitCreatedV1, LearningUnitDeletedV1, LearningUnitSenseConfirmedV1, OutboxEventId,
    };
    use learning::application::ports::PortUnavailable;
    use learning::domain::learning_unit::{LearningUnitId, SenseId as LearningSenseId};
    use shared_kernel::ServerInstant;

    use super::*;
    use crate::workers::NoopOutboxWorkerSignals;

    fn created(event: u8, unit: u8, senses: &[u8]) -> ClaimedEvent {
        ClaimedEvent {
            event_id: OutboxEventId::from_bytes([event; 16]),
            event: LearningUnitEvent::Created(LearningUnitCreatedV1 {
                unit_id: LearningUnitId::from_bytes([unit; 16]),
                sense_ids: senses
                    .iter()
                    .map(|sense| LearningSenseId::from_bytes([*sense; 16]))
                    .collect(),
                occurred_at: ServerInstant::from_unix_micros(1),
            }),
            attempt_count: 1,
        }
    }

    fn confirmed(event: u8, unit: u8, sense: u8) -> ClaimedEvent {
        ClaimedEvent {
            event_id: OutboxEventId::from_bytes([event; 16]),
            event: LearningUnitEvent::SenseConfirmed(LearningUnitSenseConfirmedV1 {
                unit_id: LearningUnitId::from_bytes([unit; 16]),
                sense_id: LearningSenseId::from_bytes([sense; 16]),
                occurred_at: ServerInstant::from_unix_micros(3),
            }),
            attempt_count: 1,
        }
    }

    fn deleted(event: u8, unit: u8) -> ClaimedEvent {
        ClaimedEvent {
            event_id: OutboxEventId::from_bytes([event; 16]),
            event: LearningUnitEvent::Deleted(LearningUnitDeletedV1 {
                unit_id: LearningUnitId::from_bytes([unit; 16]),
                sense_ids: Vec::new(),
                occurred_at: ServerInstant::from_unix_micros(2),
            }),
            attempt_count: 1,
        }
    }

    /// Events in claim order; an event stays queued until it is acknowledged.
    #[derive(Default)]
    struct FakeOutbox {
        queue: Mutex<VecDeque<ClaimedEvent>>,
        failures: Mutex<Vec<&'static str>>,
        lost_acks: Mutex<u32>,
    }

    #[async_trait]
    impl LearningOutbox for FakeOutbox {
        async fn claim(&self) -> Result<Option<ClaimedEvent>, PortUnavailable> {
            Ok(self.queue.lock().expect("queue").front().cloned())
        }

        async fn acknowledge(&self, id: OutboxEventId) -> Result<(), PortUnavailable> {
            let mut lost = self.lost_acks.lock().expect("lost");
            if *lost > 0 {
                *lost -= 1;
                return Err(PortUnavailable);
            }
            self.queue
                .lock()
                .expect("queue")
                .retain(|claimed| claimed.event_id != id);
            Ok(())
        }

        async fn record_failure(
            &self,
            _: OutboxEventId,
            error_code: &'static str,
        ) -> Result<(), PortUnavailable> {
            self.failures.lock().expect("failures").push(error_code);
            Ok(())
        }
    }

    /// References with an inbox, as the contract of `SenseReferenceStore` states.
    #[derive(Default)]
    struct FakeReferences {
        inbox: Mutex<BTreeSet<[u8; 16]>>,
        /// First bytes of sense and unit.
        references: Mutex<BTreeSet<(u8, u8)>>,
        unavailable: Mutex<bool>,
    }

    #[async_trait]
    impl SenseReferenceStore for FakeReferences {
        async fn apply(&self, event: &UnitEvent) -> Result<UnitEventDelivery, KnowledgeStoreError> {
            if *self.unavailable.lock().expect("unavailable") {
                return Err(KnowledgeStoreError::Unavailable);
            }
            if !self.inbox.lock().expect("inbox").insert(event.event_id.0) {
                return Ok(UnitEventDelivery::AlreadyProcessed);
            }
            let unit = event.unit_id.0[0];
            let mut references = self.references.lock().expect("references");
            match &event.change {
                UnitChange::Created { sense_ids } => {
                    references.extend(sense_ids.iter().map(|sense| (sense.as_bytes()[0], unit)));
                }
                UnitChange::Confirmed { sense_id } => {
                    references.insert((sense_id.as_bytes()[0], unit));
                }
                UnitChange::Deleted => references.retain(|(_, held_by)| *held_by != unit),
            }
            Ok(UnitEventDelivery::Applied)
        }
    }

    fn worker(
        events: impl IntoIterator<Item = ClaimedEvent>,
    ) -> (LearningOutboxWorker, Arc<FakeOutbox>, Arc<FakeReferences>) {
        let outbox = Arc::new(FakeOutbox::default());
        outbox.queue.lock().expect("queue").extend(events);
        let references = Arc::new(FakeReferences::default());
        let worker = LearningOutboxWorker::new(
            outbox.clone(),
            references.clone(),
            Arc::new(NoopOutboxWorkerSignals),
            Duration::ZERO,
        );
        (worker, outbox, references)
    }

    fn held(references: &FakeReferences) -> Vec<(u8, u8)> {
        let references = references.references.lock().expect("references");
        references.iter().copied().collect()
    }

    #[tokio::test]
    async fn references_follow_created_and_deleted_units() {
        let (worker, outbox, references) = worker([
            created(1, 5, &[0x11, 0x12]),
            created(2, 6, &[0x11]),
            deleted(3, 5),
        ]);
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        assert_eq!(held(&references), [(0x11, 5), (0x11, 6), (0x12, 5)]);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        assert_eq!(held(&references), [(0x11, 6)]);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Idle);
        assert!(outbox.failures.lock().expect("failures").is_empty());
    }

    #[tokio::test]
    async fn a_confirmed_sense_becomes_a_reference_of_its_unit() {
        let (worker, _, references) = worker([
            created(1, 5, &[0x11]),
            confirmed(2, 5, 0x12),
            confirmed(3, 5, 0x11),
        ]);
        let stop = OutboxWorkerStop::new();
        for _ in 0..3 {
            assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        }
        assert_eq!(held(&references), [(0x11, 5), (0x12, 5)]);
    }

    #[tokio::test]
    async fn an_event_redelivered_after_a_lost_acknowledgement_is_applied_once() {
        let (worker, outbox, references) = worker([created(1, 5, &[0x11])]);
        *outbox.lost_acks.lock().expect("lost") = 1;
        let stop = OutboxWorkerStop::new();
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::AckPending);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::AlreadyDelivered);
        assert_eq!(held(&references), [(0x11, 5)]);
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Idle);
    }

    #[tokio::test]
    async fn a_failed_delivery_is_recorded_and_stays_in_the_outbox() {
        let (worker, outbox, references) = worker([created(1, 5, &[0x11])]);
        *references.unavailable.lock().expect("unavailable") = true;
        let stop = OutboxWorkerStop::new();
        assert_eq!(
            worker.tick(&stop).await,
            OutboxWorkerTick::RetryScheduled { attempt_count: 1 }
        );
        assert_eq!(
            *outbox.failures.lock().expect("failures"),
            [ERROR_DELIVERY_UNAVAILABLE]
        );
        *references.unavailable.lock().expect("unavailable") = false;
        assert_eq!(worker.tick(&stop).await, OutboxWorkerTick::Delivered);
        stop.request_stop();
        worker.run_until_stopped(&stop).await;
        assert_eq!(
            worker.tick(&stop).await,
            OutboxWorkerTick::StoppedWithoutClaim
        );
    }
}
