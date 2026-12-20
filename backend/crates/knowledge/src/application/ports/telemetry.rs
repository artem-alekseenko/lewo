//! Lookup telemetry port (018 spec Observability).
//!
//! The lookup reports each source call, quota skip, quota used ratio and missing
//! active source version here. Typed forms and lookup keys never cross this port.

use crate::domain::provenance::SourceId;

use super::source::QuotaPeriod;

/// Closed outcome of one source call or quota skip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceCallOutcome {
    Answered,
    Unavailable,
    /// The source has no active version (FM-008).
    NoActiveVersion,
    QuotaExceeded,
    /// The quota guard refused or failed, so the source was not called (FM-009).
    SkippedByQuota,
    TimedOut,
}

/// Receives lookup signals. Implementations must not block.
pub trait LookupTelemetry: Send + Sync {
    fn source_call(&self, source_id: &SourceId, outcome: SourceCallOutcome);

    /// Used share of the declared free quota of a metered source in its period.
    fn quota_used_ratio(&self, source_id: &SourceId, ratio: f64, period: QuotaPeriod);
}

/// Telemetry that drops every signal.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoLookupTelemetry;

impl LookupTelemetry for NoLookupTelemetry {
    fn source_call(&self, _: &SourceId, _: SourceCallOutcome) {}

    fn quota_used_ratio(&self, _: &SourceId, _: f64, _: QuotaPeriod) {}
}
