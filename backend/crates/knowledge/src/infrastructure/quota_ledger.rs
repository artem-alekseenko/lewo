//! PostgreSQL free-quota ledger (ADR 0003 section 2, research R7, FR-011, FM-009).
//!
//! One row per (source, period) in `knowledge.source_quota_ledger`. Period
//! boundaries come from PostgreSQL `now()` truncated at UTC, never from the
//! application clock.

use std::fmt;

use async_trait::async_trait;
use sqlx::PgPool;

use crate::application::ports::quota::{QuotaGrant, QuotaGuard, QuotaGuardError};
use crate::application::ports::{QuotaPeriod, QuotaPolicy, SourceDeclaration};
use crate::domain::provenance::SourceId;

/// Reserves `cost` in one atomic statement. The row of the current period is
/// created on first use. The reservation only succeeds when used plus reserved
/// plus cost stays within the cap and the source is not exhausted.
const RESERVE_SQL: &str = "\
INSERT INTO knowledge.source_quota_ledger AS l
    (source_id, period_start, used, reserved, exhausted_until)
SELECT $1::text, date_trunc($2::text, now(), 'UTC'), 0, $3::bigint, NULL
WHERE $3::bigint <= $4::bigint
ON CONFLICT (source_id, period_start) DO UPDATE
SET reserved = l.reserved + EXCLUDED.reserved
WHERE l.used + l.reserved + EXCLUDED.reserved <= $4::bigint
  AND (l.exhausted_until IS NULL OR l.exhausted_until <= now())
RETURNING (extract(epoch FROM l.period_start) * 1000000)::bigint";

/// Moves a reservation to `used`.
const SETTLE_SQL: &str = "\
UPDATE knowledge.source_quota_ledger
SET reserved = reserved - $3, used = used + $3
WHERE source_id = $1
  AND period_start = 'epoch'::timestamptz + $2::bigint::double precision * interval '1 microsecond'
  AND reserved >= $3";

/// Releases a reservation after a provider quota error and marks the source
/// exhausted until the end of the reservation's period.
const EXHAUST_SQL: &str = "\
UPDATE knowledge.source_quota_ledger
SET reserved = reserved - $3,
    exhausted_until = date_add(period_start, ('1 ' || $4::text)::interval, 'UTC')
WHERE source_id = $1
  AND period_start = 'epoch'::timestamptz + $2::bigint::double precision * interval '1 microsecond'
  AND reserved >= $3";

/// Used plus reserved cost of the current period; no row means nothing is used.
const USED_SQL: &str = "\
SELECT used + reserved
FROM knowledge.source_quota_ledger
WHERE source_id = $1 AND period_start = date_trunc($2::text, now(), 'UTC')";

/// A cost reserved in the ledger for one call to a source.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "a reservation must be settled or released as exhausted"]
pub struct QuotaReservation {
    source_id: SourceId,
    period: QuotaPeriod,
    /// Start of the database period, in microseconds since the Unix epoch.
    period_start_micros: i64,
    cost: i64,
}

impl QuotaReservation {
    #[must_use]
    pub fn source_id(&self) -> &SourceId {
        &self.source_id
    }

    #[must_use]
    pub const fn period_start_micros(&self) -> i64 {
        self.period_start_micros
    }
}

/// Result of a reservation attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuotaDecision {
    /// The call is covered by the free quota.
    Reserved(QuotaReservation),
    /// The cap would be exceeded or the source is exhausted: skip it (FM-009).
    Refused,
    /// The source declares no free quota, so the ledger was not used.
    Unmetered,
}

/// Ledger failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaLedgerError {
    /// The database could not be reached or rejected the statement.
    Unavailable,
    /// The reservation is no longer present in the ledger.
    ReservationMissing,
}

impl fmt::Display for QuotaLedgerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("quota ledger is unavailable"),
            Self::ReservationMissing => f.write_str("quota reservation is missing"),
        }
    }
}

impl std::error::Error for QuotaLedgerError {}

/// PostgreSQL adapter of the free-quota guard.
#[derive(Clone)]
pub struct PgQuotaLedger {
    pool: PgPool,
}

impl PgQuotaLedger {
    #[must_use]
    pub const fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Reserves `cost` units of `policy` for `source_id` in the current period.
    ///
    /// # Errors
    ///
    /// Returns [`QuotaLedgerError::Unavailable`] when the statement fails.
    pub async fn reserve(
        &self,
        source_id: &SourceId,
        policy: &QuotaPolicy,
        cost: u64,
    ) -> Result<QuotaDecision, QuotaLedgerError> {
        let Ok(cost) = i64::try_from(cost) else {
            return Ok(QuotaDecision::Refused);
        };
        let period_start_micros: Option<i64> = sqlx::query_scalar(RESERVE_SQL)
            .bind(source_id.as_str())
            .bind(period_unit(policy.period))
            .bind(cost)
            .bind(cap(policy))
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(match period_start_micros {
            Some(period_start_micros) => QuotaDecision::Reserved(QuotaReservation {
                source_id: source_id.clone(),
                period: policy.period,
                period_start_micros,
                cost,
            }),
            None => QuotaDecision::Refused,
        })
    }

    /// Reserves `cost` under the declared quota of a source. A source without a
    /// quota skips the ledger and is [`QuotaDecision::Unmetered`].
    ///
    /// # Errors
    ///
    /// Returns [`QuotaLedgerError::Unavailable`] when the statement fails.
    pub async fn reserve_for(
        &self,
        declaration: &SourceDeclaration,
        cost: u64,
    ) -> Result<QuotaDecision, QuotaLedgerError> {
        match &declaration.quota {
            Some(policy) => self.reserve(&declaration.source_id, policy, cost).await,
            None => Ok(QuotaDecision::Unmetered),
        }
    }

    /// Moves the reserved cost to `used` after the call was sent.
    ///
    /// # Errors
    ///
    /// Returns [`QuotaLedgerError::Unavailable`] when the statement fails and
    /// [`QuotaLedgerError::ReservationMissing`] when no matching reservation exists.
    pub async fn settle(&self, reservation: QuotaReservation) -> Result<(), QuotaLedgerError> {
        let result = sqlx::query(SETTLE_SQL)
            .bind(reservation.source_id.as_str())
            .bind(reservation.period_start_micros)
            .bind(reservation.cost)
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        affected_one(result.rows_affected())
    }

    /// Records a provider quota error: the reservation is released and the source
    /// is exhausted until its period ends.
    ///
    /// # Errors
    ///
    /// Returns [`QuotaLedgerError::Unavailable`] when the statement fails and
    /// [`QuotaLedgerError::ReservationMissing`] when no matching reservation exists.
    pub async fn mark_exhausted(
        &self,
        reservation: QuotaReservation,
    ) -> Result<(), QuotaLedgerError> {
        let result = sqlx::query(EXHAUST_SQL)
            .bind(reservation.source_id.as_str())
            .bind(reservation.period_start_micros)
            .bind(reservation.cost)
            .bind(period_unit(reservation.period))
            .execute(&self.pool)
            .await
            .map_err(unavailable)?;
        affected_one(result.rows_affected())
    }

    /// Used plus reserved share of `policy.limit` for `source_id` in the current
    /// period (018 spec `knowledge_quota_used_ratio`).
    ///
    /// # Errors
    ///
    /// Returns [`QuotaLedgerError::Unavailable`] when the statement fails.
    pub async fn used_ratio(
        &self,
        source_id: &SourceId,
        policy: &QuotaPolicy,
    ) -> Result<f64, QuotaLedgerError> {
        let used: Option<i64> = sqlx::query_scalar(USED_SQL)
            .bind(source_id.as_str())
            .bind(period_unit(policy.period))
            .fetch_optional(&self.pool)
            .await
            .map_err(unavailable)?;
        Ok(ratio(used.unwrap_or(0), policy.limit))
    }
}

#[async_trait]
impl QuotaGuard for PgQuotaLedger {
    type Reservation = QuotaReservation;

    async fn reserve(
        &self,
        declaration: &SourceDeclaration,
        cost: u64,
    ) -> Result<QuotaGrant<QuotaReservation>, QuotaGuardError> {
        Ok(match self.reserve_for(declaration, cost).await {
            Ok(QuotaDecision::Reserved(reservation)) => QuotaGrant::Reserved(reservation),
            Ok(QuotaDecision::Refused) => QuotaGrant::Refused,
            Ok(QuotaDecision::Unmetered) => QuotaGrant::Unmetered,
            Err(_) => return Err(QuotaGuardError),
        })
    }

    async fn settle(&self, reservation: QuotaReservation) -> Result<(), QuotaGuardError> {
        Self::settle(self, reservation)
            .await
            .map_err(|_| QuotaGuardError)
    }

    async fn mark_exhausted(&self, reservation: QuotaReservation) -> Result<(), QuotaGuardError> {
        Self::mark_exhausted(self, reservation)
            .await
            .map_err(|_| QuotaGuardError)
    }

    async fn used_ratio(
        &self,
        declaration: &SourceDeclaration,
    ) -> Result<Option<f64>, QuotaGuardError> {
        match &declaration.quota {
            Some(policy) => Self::used_ratio(self, &declaration.source_id, policy)
                .await
                .map(Some)
                .map_err(|_| QuotaGuardError),
            None => Ok(None),
        }
    }
}

/// `used / limit`; a zero limit counts as fully used.
fn ratio(used: i64, limit: u64) -> f64 {
    if limit == 0 {
        return 1.0;
    }
    used.max(0) as f64 / limit as f64
}

/// `floor(limit * margin)`, with the margin in whole percent.
fn cap(policy: &QuotaPolicy) -> i64 {
    let cap = u128::from(policy.limit) * u128::from(policy.margin.percent()) / 100;
    i64::try_from(cap).unwrap_or(i64::MAX)
}

/// PostgreSQL `date_trunc` field and interval unit of a period.
const fn period_unit(period: QuotaPeriod) -> &'static str {
    match period {
        QuotaPeriod::HourlyUtc => "hour",
        QuotaPeriod::DailyUtc => "day",
        QuotaPeriod::CalendarMonthUtc => "month",
    }
}

fn affected_one(rows: u64) -> Result<(), QuotaLedgerError> {
    if rows == 1 {
        Ok(())
    } else {
        Err(QuotaLedgerError::ReservationMissing)
    }
}

fn unavailable(_: sqlx::Error) -> QuotaLedgerError {
    QuotaLedgerError::Unavailable
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::ports::{QuotaMargin, QuotaScope, QuotaUnit};

    fn policy(limit: u64, margin: QuotaMargin) -> QuotaPolicy {
        QuotaPolicy {
            unit: QuotaUnit::Requests,
            limit,
            period: QuotaPeriod::DailyUtc,
            scope: QuotaScope::PerKey,
            margin,
        }
    }

    #[test]
    fn cap_is_floor_of_limit_times_default_margin() {
        assert_eq!(cap(&policy(10, QuotaMargin::default())), 9);
        assert_eq!(cap(&policy(15, QuotaMargin::default())), 13);
        assert_eq!(cap(&policy(1, QuotaMargin::default())), 0);
    }

    #[test]
    fn used_ratio_is_used_over_declared_limit() {
        assert!((ratio(9, 10) - 0.9).abs() < f64::EPSILON);
        assert!(ratio(0, 10).abs() < f64::EPSILON);
        assert!((ratio(3, 0) - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn cap_saturates_for_huge_limits() {
        let full = QuotaMargin::from_percent(100).expect("valid margin");
        assert_eq!(cap(&policy(u64::MAX, full)), i64::MAX);
    }
}
