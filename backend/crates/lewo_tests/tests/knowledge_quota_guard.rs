//! Feature 018 free-quota guard (T018, research R7, FR-011, FM-009, SC-005).
//!
//! The ledger runs as the runtime role `lewo_knowledge` on PostgreSQL server time.
//! 50 concurrent reservations against a quota of 10 never pass the 90% margin. A
//! provider 429 marks the source exhausted until its period resets, and no call is
//! sent meanwhile. A source without a quota never touches the ledger.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, ensure};
use api_runtime::composition::migrate::{MigrationConnection, run_reviewed_migrations};
use async_trait::async_trait;
use knowledge::application::ports::{
    KnowledgeSource, PrivacyClass, QuotaMargin, QuotaPeriod, QuotaPolicy, QuotaScope, QuotaUnit,
    SourceAnswer, SourceDeclaration, SourceError, SourceKind, SourceRequest, StoragePermission,
};
use knowledge::domain::language::{LanguageCatalogue, LanguageTag};
use knowledge::domain::provenance::{Licence, SourceId};
use knowledge::infrastructure::quota_ledger::{PgQuotaLedger, QuotaDecision};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use test_support::{IsolatedDatabase, PostgresTestEnv};
use tokio::sync::Barrier;

const CONCURRENT: usize = 50;
const QUOTA_LIMIT: u64 = 10;
/// floor(10 * 0.9): the default margin of ADR 0003 section 2.
const MARGIN_CAP: i64 = 9;

struct Catalogue;

impl LanguageCatalogue for Catalogue {
    fn contains(&self, tag: &str) -> bool {
        matches!(tag, "en" | "sr-Cyrl")
    }
}

/// In-test source whose provider always answers HTTP 429 (quota exceeded).
struct ThrottledSource {
    declaration: SourceDeclaration,
    calls: AtomicUsize,
}

#[async_trait]
impl KnowledgeSource for ThrottledSource {
    fn declaration(&self) -> &SourceDeclaration {
        &self.declaration
    }

    async fn lookup(&self, _: &SourceRequest) -> Result<SourceAnswer, SourceError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Err(SourceError::QuotaExceeded)
    }
}

fn declaration(source_id: &str, quota: Option<QuotaPolicy>) -> SourceDeclaration {
    SourceDeclaration {
        source_id: SourceId::parse(source_id).expect("source id"),
        declaration_version: 1,
        licence: Licence::parse("CC-BY-SA-4.0").expect("licence"),
        storage_permission: StoragePermission::Store,
        kind: SourceKind::Dictionary,
        languages: vec!["en".to_owned(), "sr-Cyrl".to_owned()],
        privacy_class: PrivacyClass::ThirdParty,
        quota,
        attribution_template: "https://example.org/{form}".to_owned(),
    }
}

fn daily_quota_of_ten() -> QuotaPolicy {
    QuotaPolicy {
        unit: QuotaUnit::Requests,
        limit: QUOTA_LIMIT,
        period: QuotaPeriod::DailyUtc,
        scope: QuotaScope::PerKey,
        margin: QuotaMargin::default(),
    }
}

fn request() -> SourceRequest {
    SourceRequest {
        language: LanguageTag::parse("en", &Catalogue).expect("en"),
        lookup_key: "bank".to_owned(),
        target_languages: vec![LanguageTag::parse("sr-Cyrl", &Catalogue).expect("sr-Cyrl")],
    }
}

/// Migrated isolated database plus a pool of `connections` sessions as `lewo_knowledge`.
async fn runtime_pool(db: &IsolatedDatabase, connections: u32) -> Result<PgPool> {
    run_reviewed_migrations(&MigrationConnection::new(db.database_url()))
        .await
        .context("apply reviewed migrations")?;
    PgPoolOptions::new()
        .max_connections(connections)
        .after_connect(|connection, _metadata| {
            Box::pin(async move {
                sqlx::query("SET ROLE lewo_knowledge")
                    .execute(&mut *connection)
                    .await?;
                Ok(())
            })
        })
        .connect(&db.database_url())
        .await
        .context("connect runtime pool")
}

/// `(used, reserved)` summed over all periods of a source.
async fn ledger_totals(pool: &PgPool, source_id: &str) -> Result<(i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(SUM(used), 0)::bigint, COALESCE(SUM(reserved), 0)::bigint
           FROM knowledge.source_quota_ledger WHERE source_id = $1",
    )
    .bind(source_id)
    .fetch_one(pool)
    .await?)
}

/// Runs `CONCURRENT` simultaneous reservations; returns the granted ones and their costs.
async fn reserve_concurrently(
    ledger: &PgQuotaLedger,
    declaration: &Arc<SourceDeclaration>,
    cost_of: fn(usize) -> u64,
) -> Result<Vec<(QuotaDecision, u64)>> {
    let barrier = Arc::new(Barrier::new(CONCURRENT));
    let mut tasks = Vec::with_capacity(CONCURRENT);
    for index in 0..CONCURRENT {
        let (ledger, declaration, barrier) = (
            ledger.clone(),
            Arc::clone(declaration),
            Arc::clone(&barrier),
        );
        let cost = cost_of(index);
        tasks.push(tokio::spawn(async move {
            barrier.wait().await;
            ledger
                .reserve_for(&declaration, cost)
                .await
                .map(|d| (d, cost))
        }));
    }
    let mut decisions = Vec::with_capacity(CONCURRENT);
    for task in tasks {
        decisions.push(task.await?.map_err(anyhow::Error::from)?);
    }
    Ok(decisions)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn fifty_concurrent_reservations_never_exceed_the_margin() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_quota_conc").await?;
    let pool = runtime_pool(&db, 50).await?;
    let ledger = PgQuotaLedger::new(pool.clone());

    // Unit costs: exactly the margin is granted, the rest is refused.
    let unit = Arc::new(declaration("quota-unit", Some(daily_quota_of_ten())));
    let decisions = reserve_concurrently(&ledger, &unit, |_| 1).await?;
    let granted: Vec<_> = decisions
        .into_iter()
        .filter_map(|(decision, _)| match decision {
            QuotaDecision::Reserved(reservation) => Some(reservation),
            QuotaDecision::Refused => None,
            QuotaDecision::Unmetered => panic!("a declared quota must use the ledger"),
        })
        .collect();
    assert_eq!(granted.len(), 9, "only floor(10 * 0.9) unit reservations");
    assert_eq!(ledger_totals(&pool, "quota-unit").await?, (0, MARGIN_CAP));

    // Settled reservations still count: a second wave gets nothing.
    for reservation in granted {
        ledger.settle(reservation).await?;
    }
    assert_eq!(ledger_totals(&pool, "quota-unit").await?, (MARGIN_CAP, 0));
    let again = reserve_concurrently(&ledger, &unit, |_| 1).await?;
    assert!(
        again
            .iter()
            .all(|(d, _)| matches!(d, QuotaDecision::Refused))
    );
    assert_eq!(ledger_totals(&pool, "quota-unit").await?, (MARGIN_CAP, 0));

    // Mixed costs (1 to 3, 100 units requested): the granted total stays within the margin.
    let mixed = Arc::new(declaration("quota-mixed", Some(daily_quota_of_ten())));
    let decisions = reserve_concurrently(&ledger, &mixed, |i| (i % 3) as u64 + 1).await?;
    let granted_cost: u64 = decisions
        .iter()
        .filter(|(d, _)| matches!(d, QuotaDecision::Reserved(_)))
        .map(|(_, cost)| cost)
        .sum();
    ensure!(granted_cost > 0, "some reservation must succeed");
    ensure!(
        granted_cost <= MARGIN_CAP as u64,
        "granted {granted_cost} exceeds the margin"
    );
    let (used, reserved) = ledger_totals(&pool, "quota-mixed").await?;
    assert_eq!((used, reserved), (0, granted_cost as i64));

    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn quota_error_exhausts_the_source_until_the_period_resets() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_quota_429").await?;
    let pool = runtime_pool(&db, 2).await?;
    let ledger = PgQuotaLedger::new(pool.clone());
    let source = ThrottledSource {
        declaration: declaration("quota-throttled", Some(daily_quota_of_ten())),
        calls: AtomicUsize::new(0),
    };

    // First call is covered by the quota; the provider answers 429.
    let QuotaDecision::Reserved(reservation) = ledger.reserve_for(source.declaration(), 1).await?
    else {
        panic!("the first reservation must succeed");
    };
    assert_eq!(
        source.lookup(&request()).await,
        Err(SourceError::QuotaExceeded)
    );
    ledger.mark_exhausted(reservation).await?;
    assert_eq!(ledger_totals(&pool, "quota-throttled").await?, (0, 0));

    // Exhausted until the end of the current UTC day, by database time.
    let until_period_end: bool = sqlx::query_scalar(
        "SELECT exhausted_until = date_add(period_start, interval '1 day', 'UTC')
                AND period_start = date_trunc('day', now(), 'UTC')
           FROM knowledge.source_quota_ledger WHERE source_id = 'quota-throttled'",
    )
    .fetch_one(&pool)
    .await?;
    assert!(until_period_end, "exhausted_until must be the period end");

    // FM-009: within the period every reservation is refused and no call is sent.
    for _ in 0..3 {
        assert_eq!(
            ledger.reserve_for(source.declaration(), 1).await?,
            QuotaDecision::Refused
        );
    }
    assert_eq!(
        source.calls.load(Ordering::SeqCst),
        1,
        "no call after a 429"
    );

    // Period reset: move the exhausted row one period into the past (owner session),
    // so the current period starts fresh.
    let owner = db.connect_pool().await?;
    sqlx::query(
        "UPDATE knowledge.source_quota_ledger
            SET period_start = period_start - interval '1 day',
                exhausted_until = exhausted_until - interval '1 day'
          WHERE source_id = 'quota-throttled'",
    )
    .execute(&owner)
    .await?;
    owner.close().await;
    let QuotaDecision::Reserved(reservation) = ledger.reserve_for(source.declaration(), 1).await?
    else {
        panic!("the source must be usable after the period resets");
    };
    ledger.settle(reservation).await?;
    let periods: i64 = sqlx::query_scalar(
        "SELECT COUNT(*)::bigint FROM knowledge.source_quota_ledger
          WHERE source_id = 'quota-throttled'",
    )
    .fetch_one(&pool)
    .await?;
    assert_eq!(periods, 2, "the new period has its own ledger row");
    assert_eq!(ledger_totals(&pool, "quota-throttled").await?, (1, 0));

    pool.close().await;
    db.cleanup().await
}

#[tokio::test]
async fn source_without_quota_skips_the_ledger() -> Result<()> {
    let env = PostgresTestEnv::start().await?;
    let db = env.create_isolated_database("knowledge_quota_none").await?;
    let pool = runtime_pool(&db, 2).await?;
    let ledger = PgQuotaLedger::new(pool.clone());
    let local = declaration("wiktionary-en-wiktextract", None);

    for _ in 0..20 {
        assert_eq!(
            ledger.reserve_for(&local, 1).await?,
            QuotaDecision::Unmetered
        );
    }
    let rows: i64 =
        sqlx::query_scalar("SELECT COUNT(*)::bigint FROM knowledge.source_quota_ledger")
            .fetch_one(&pool)
            .await?;
    assert_eq!(
        rows, 0,
        "a source without a quota must not touch the ledger"
    );

    pool.close().await;
    db.cleanup().await
}
