//! Reviewed-migration runner (Phase 7 / T051).
//!
//! Compile-time embeds the five reviewed migration directories into one globally ordered
//! SQLx ledger; rejects duplicate migration versions; uses migration locking; preserves
//! SQLx checksum enforcement; returns credential-redacted errors. Does not discover
//! migrations from the runtime filesystem. Never starts HTTP, workers, static assets,
//! telemetry, Firebase, or catalogue import. Migration-owner credentials stay outside
//! ordinary [`crate::config::settings::RuntimeSettings`]. Legal document rows are not
//! seeded; an empty registry remains fail-closed (FR-012).

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::postgres::PgPoolOptions;
use sqlx::{PgPool, Row};
use thiserror::Error;

/// Environment variable for the dedicated migration-owner database URL.
pub const MIGRATION_DATABASE_URL_ENV: &str = "LEWO_DATABASE_MIGRATION_URL";

/// Opaque migration-owner connection credential.
///
/// The raw URL is private. Only functions in this module may use it to connect.
#[derive(Clone)]
pub struct MigrationConnection {
    url: String,
}

impl MigrationConnection {
    /// Construct from an injected URL (tests / Compose wiring).
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self { url: url.into() }
    }

    /// Load from [`MIGRATION_DATABASE_URL_ENV`]. Fails closed when missing or empty.
    pub fn from_env() -> Result<Self, MigrationError> {
        match std::env::var(MIGRATION_DATABASE_URL_ENV) {
            Ok(url) if !url.trim().is_empty() => Ok(Self {
                url: url.trim().to_owned(),
            }),
            _ => Err(MigrationError::MissingMigrationUrl),
        }
    }
}

impl fmt::Debug for MigrationConnection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MigrationConnection")
            .field("url", &"REDACTED")
            .finish()
    }
}

/// Summary of a successful migrate run (no connection secrets).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Total reviewed migrations embedded in the binary.
    pub reviewed_count: usize,
    /// How many migrations were newly applied in this invocation.
    pub newly_applied: usize,
    /// Deterministic reviewed versions in ledger order.
    pub versions: Vec<i64>,
}

/// Bounded migration failures. Messages never include URLs, usernames, passwords, or hosts.
#[derive(Debug, Error)]
pub enum MigrationError {
    #[error("migration database URL is missing or empty")]
    MissingMigrationUrl,
    #[error("migration versions are not globally unique")]
    DuplicateMigrationVersion,
    #[error("failed to connect as migration owner")]
    Connect,
    #[error("failed to apply reviewed migrations")]
    Apply,
    #[error("migration checksum validation failed")]
    ChecksumMismatch,
    #[error("failed to inspect migration ledger")]
    Ledger,
    #[error("applied migration versions do not match the reviewed ledger")]
    MigrationVersionMismatch,
}

/// Compile-time embedded reviewed migrator
/// (identity → profile → onboarding → roles → account_policy → knowledge → learning).
///
/// Returns [`MigrationError::DuplicateMigrationVersion`] when the embedded set is invalid
/// rather than panicking.
pub fn reviewed_migrator() -> Result<Migrator, MigrationError> {
    let parts = [
        sqlx::migrate!("../../migrations/identity_access"),
        sqlx::migrate!("../../migrations/language_profile"),
        sqlx::migrate!("../../migrations/onboarding"),
        sqlx::migrate!("../../migrations/_roles"),
        sqlx::migrate!("../../migrations/account_policy"),
        sqlx::migrate!("../../migrations/knowledge"),
        sqlx::migrate!("../../migrations/learning"),
    ];
    let mut migrations = Vec::new();
    for part in parts {
        migrations.extend(part.migrations.iter().cloned());
    }
    migrations.sort();
    let mut seen = BTreeSet::new();
    for migration in &migrations {
        if !seen.insert(migration.version) {
            return Err(MigrationError::DuplicateMigrationVersion);
        }
    }
    let mut migrator = Migrator::with_migrations(migrations);
    migrator.set_ignore_missing(false);
    migrator.set_locking(true);
    Ok(migrator)
}

/// Apply all reviewed migrations using the opaque migration-owner connection.
pub async fn run_reviewed_migrations(
    connection: &MigrationConnection,
) -> Result<MigrationReport, MigrationError> {
    if connection.url.trim().is_empty() {
        return Err(MigrationError::MissingMigrationUrl);
    }

    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect(connection.url.as_str())
        .await
        .map_err(|_| MigrationError::Connect)?;

    apply_reviewed_with_pool(&pool).await
}

async fn apply_reviewed_with_pool(pool: &PgPool) -> Result<MigrationReport, MigrationError> {
    let migrator = reviewed_migrator()?;
    let versions: Vec<i64> = migrator.migrations.iter().map(|m| m.version).collect();
    let reviewed_count = versions.len();

    let before = applied_versions(pool).await?;

    match migrator.run(pool).await {
        Ok(()) => {
            let after = applied_versions(pool).await?;
            let newly_applied = after.difference(&before).count();
            Ok(MigrationReport {
                reviewed_count,
                newly_applied,
                versions,
            })
        }
        Err(err) => match err {
            // SQLx surfaces checksum drift as VersionMismatch ("previously applied but
            // has been modified"); map that to our bounded checksum error.
            sqlx::migrate::MigrateError::VersionMismatch(_) => {
                Err(MigrationError::ChecksumMismatch)
            }
            other => {
                let msg = other.to_string().to_ascii_lowercase();
                if msg.contains("checksum") || msg.contains("has been modified") {
                    Err(MigrationError::ChecksumMismatch)
                } else {
                    Err(MigrationError::Apply)
                }
            }
        },
    }
}

/// Reviewed migration versions embedded in the binary, in ledger order.
pub fn expected_reviewed_migration_versions() -> Result<Vec<i64>, MigrationError> {
    let migrator = reviewed_migrator()?;
    Ok(migrator.migrations.iter().map(|m| m.version).collect())
}

/// Fail closed unless the applied SQLx ledger exactly matches the reviewed embed.
///
/// Callers supply a pool that may `SELECT` `public._sqlx_migrations`. Capability-role
/// pools that cannot read the ledger fail closed as [`MigrationError::Ledger`].
pub async fn reviewed_migration_ledger_matches_expected(
    pool: &PgPool,
) -> Result<(), MigrationError> {
    let expected: BTreeSet<i64> = expected_reviewed_migration_versions()?
        .into_iter()
        .collect();
    let applied = applied_versions(pool).await?;
    if applied == expected {
        Ok(())
    } else {
        Err(MigrationError::MigrationVersionMismatch)
    }
}

async fn applied_versions(pool: &PgPool) -> Result<BTreeSet<i64>, MigrationError> {
    // Table may not exist yet on a fresh database; treat as empty.
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1
              FROM information_schema.tables
             WHERE table_schema = 'public'
               AND table_name = '_sqlx_migrations'
         )",
    )
    .fetch_one(pool)
    .await
    .map_err(|_| MigrationError::Ledger)?;

    if !exists {
        return Ok(BTreeSet::new());
    }

    let rows = sqlx::query("SELECT version FROM public._sqlx_migrations")
        .fetch_all(pool)
        .await
        .map_err(|_| MigrationError::Ledger)?;
    let mut set = BTreeSet::new();
    for row in rows {
        let version: i64 = row.try_get(0).map_err(|_| MigrationError::Ledger)?;
        set.insert(version);
    }
    Ok(set)
}

/// Test-only helpers for synthetic migration failure / ledger checks.
#[cfg(feature = "migration-test-harness")]
pub mod test_harness {
    use std::borrow::Cow;
    use std::time::Duration;

    use sqlx::migrate::{Migration, MigrationType, Migrator};
    use sqlx::postgres::PgPoolOptions;
    use sqlx::{AssertSqlSafe, SqlSafeStr};

    use super::{MigrationConnection, MigrationError};

    /// Run a single transactional synthetic migration (for partial-failure proofs).
    pub async fn run_synthetic_simple_migration(
        connection: &MigrationConnection,
        version: i64,
        description: &str,
        sql: &str,
    ) -> Result<(), MigrationError> {
        if connection.url.trim().is_empty() {
            return Err(MigrationError::MissingMigrationUrl);
        }
        let migration = Migration::new(
            version,
            Cow::Owned(description.to_owned()),
            MigrationType::Simple,
            AssertSqlSafe(sql.to_owned()).into_sql_str(),
            false,
        );
        let mut migrator = Migrator::with_migrations(vec![migration]);
        migrator.set_ignore_missing(false);
        migrator.set_locking(true);

        let pool = PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(Duration::from_secs(10))
            .connect(connection.url.as_str())
            .await
            .map_err(|_| MigrationError::Connect)?;

        migrator.run(&pool).await.map_err(|err| match err {
            sqlx::migrate::MigrateError::VersionMismatch(_) => MigrationError::ChecksumMismatch,
            other => {
                let msg = other.to_string().to_ascii_lowercase();
                if msg.contains("checksum") || msg.contains("has been modified") {
                    MigrationError::ChecksumMismatch
                } else {
                    MigrationError::Apply
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_connection_debug_never_exposes_values() {
        let connection = MigrationConnection::new(
            "postgresql+redact://migrate_owner:super-secret@db-host.invalid:5432/lewo",
        );
        let debug = format!("{connection:?}");
        assert!(debug.contains("MigrationConnection"));
        assert!(debug.contains("REDACTED"));
        for marker in [
            "super-secret",
            "migrate_owner",
            "db-host.invalid",
            "postgresql+redact://",
            "5432",
            "lewo",
        ] {
            assert!(!debug.contains(marker), "leaked {marker}: {debug}");
        }
    }

    #[test]
    fn reviewed_migrator_embeds_unique_global_versions() {
        let migrator = reviewed_migrator().expect("reviewed migrator");
        assert!(!migrator.migrations.is_empty());
        let mut previous = None;
        for migration in migrator.migrations.iter() {
            if let Some(prev) = previous {
                assert!(migration.version > prev);
            }
            previous = Some(migration.version);
        }
        assert_eq!(migrator.migrations[0].version / 1000, 1);
        assert_eq!(
            migrator.migrations.last().map(|m| m.version / 1000),
            Some(7)
        );
    }

    #[test]
    fn reviewed_migrator_embeds_knowledge_band_with_least_privilege() {
        let migrator = reviewed_migrator().expect("reviewed migrator");
        let knowledge: Vec<i64> = migrator
            .migrations
            .iter()
            .map(|m| m.version)
            .filter(|v| v / 1000 == 6)
            .collect();
        assert_eq!(knowledge, [6001]);
        let initial = migrator
            .migrations
            .iter()
            .find(|migration| migration.version == 6001)
            .expect("knowledge 6001");
        let sql = initial.sql.as_str().to_ascii_lowercase();
        assert!(sql.contains("'lewo_knowledge', 'lewo_knowledge_import'"));
        assert!(sql.contains("nologin"));
        assert!(!sql.contains("all tables in schema knowledge to"));
        assert!(!sql.contains("alter default privileges"));
        assert!(sql.contains("on function knowledge.delete_expired_l0(integer) from public"));
        assert!(!sql.contains("grant delete"));
    }

    #[test]
    fn reviewed_migrator_embeds_learning_band_with_roles_last() {
        let migrator = reviewed_migrator().expect("reviewed migrator");
        let learning: Vec<i64> = migrator
            .migrations
            .iter()
            .map(|m| m.version)
            .filter(|v| v / 1000 == 7)
            .collect();
        assert_eq!(learning, [7001]);
        let initial = migrator
            .migrations
            .iter()
            .find(|migration| migration.version == 7001)
            .expect("learning 7001");
        let sql = initial.sql.as_str().to_ascii_lowercase();
        let last_table = sql
            .rfind("create table learning.")
            .expect("learning tables");
        let role = sql
            .find("create role lewo_learning nologin")
            .expect("learning role");
        assert!(
            role > last_table,
            "the role and its grants follow the tables"
        );
        assert!(!sql.contains("all tables in schema learning to"));
        assert!(!sql.contains("alter default privileges"));
        assert!(!sql.contains("on schema knowledge to"));
    }

    #[test]
    fn reviewed_migrator_embeds_one_initial_migration_per_module() {
        let versions = expected_reviewed_migration_versions().expect("reviewed versions");
        assert_eq!(versions, [1001, 2001, 3001, 4001, 5001, 6001, 7001]);
        let migrator = reviewed_migrator().expect("reviewed migrator");
        let roles = migrator
            .migrations
            .iter()
            .find(|migration| migration.version == 4001)
            .expect("roles 4001");
        let sql = roles.sql.as_str().to_ascii_lowercase();
        for role in [
            "lewo_identity_access",
            "lewo_language_profile",
            "lewo_onboarding",
            "lewo_catalogue_publisher",
        ] {
            assert!(
                sql.contains(&format!(
                    "revoke all on table public._sqlx_migrations from {role};"
                )),
                "{role} cannot write the migration ledger"
            );
        }
        assert!(
            sql.contains("grant select on table public._sqlx_migrations to lewo_identity_access;")
        );
        assert!(!sql.contains("on table public._sqlx_migrations to lewo_language_profile"));
        assert!(!sql.contains("grant insert on table public._sqlx_migrations"));
        assert!(!sql.contains("all tables in schema identity_access to"));
    }

    #[test]
    fn duplicate_migration_version_error_is_bounded() {
        let err = MigrationError::DuplicateMigrationVersion;
        let msg = err.to_string();
        assert!(msg.contains("not globally unique"));
        assert!(!msg.contains("postgres://"));
        assert!(!msg.contains("password"));
    }

    #[test]
    fn expected_reviewed_versions_include_onboarding_feature_seed() {
        let versions = expected_reviewed_migration_versions().expect("reviewed versions");
        for band in 1..=3 {
            let initial: Vec<i64> = versions
                .iter()
                .copied()
                .filter(|v| v / 1000 == band)
                .collect();
            assert_eq!(
                initial,
                [band * 1000 + 1],
                "one initial migration per module"
            );
        }
        let unique: BTreeSet<i64> = versions.iter().copied().collect();
        assert_eq!(unique.len(), versions.len());
        let migrator = reviewed_migrator().expect("reviewed migrator");
        let onboarding = migrator
            .migrations
            .iter()
            .find(|migration| migration.version == 3001)
            .expect("onboarding 3001");
        let sql = onboarding.sql.as_str().to_ascii_lowercase();
        let last_table = sql
            .rfind("create table onboarding.")
            .expect("onboarding tables");
        let feature_seed = sql
            .find("insert into onboarding.onboarding_feature_configurations")
            .expect("reviewed feature seed");
        assert!(feature_seed > last_table, "seeds follow the tables");
        assert!(sql.contains("insert into onboarding.experiment_configurations"));
        assert!(
            !sql.contains("raise exception using"),
            "no drift check of seeds"
        );
    }

    #[test]
    fn reviewed_account_policy_migration_is_embedded_without_legal_document_seed() {
        let migrator = reviewed_migrator().expect("reviewed migrator");
        let account_policy: Vec<i64> = migrator
            .migrations
            .iter()
            .map(|m| m.version)
            .filter(|v| v / 1000 == 5)
            .collect();
        assert_eq!(account_policy, [5001]);
        let migration = migrator
            .migrations
            .iter()
            .find(|migration| migration.version == 5001)
            .expect("account_policy 5001");
        let raw = migration.sql.as_str();
        let sql = raw.to_ascii_lowercase();
        assert!(sql.contains("create schema account_policy"));
        assert!(sql.contains("insert into account_policy.beta_revisions"));
        assert!(sql.contains("timestamptz '2027-12-30t21:00:00z'"));
        assert!(
            !sql.contains("insert into account_policy.documents"),
            "FR-012 forbids seeding approved legal texts"
        );
        assert!(
            raw.contains(r"^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$"),
            "FR-015 document sources stay on canonical https://lewo.app"
        );
        assert!(raw.contains(r"^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$"));
        assert!(!sql.contains("www."));
        assert!(!sql.contains("service-account"));
        assert!(!sql.contains("firebase_web"));
        assert!(sql.contains("erase_principal"));
        assert!(sql.contains("expire_security_audit"));
        assert!(sql.contains("delete from account_policy.evidence_events"));
        assert!(!sql.contains("expire_evidence"));
    }

    #[test]
    fn migration_version_mismatch_error_is_bounded() {
        let msg = MigrationError::MigrationVersionMismatch.to_string();
        assert!(msg.contains("do not match"));
        assert!(!msg.contains("postgres://"));
        assert!(!msg.contains("password"));
    }
}
