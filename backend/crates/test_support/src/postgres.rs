//! PostgreSQL 19.0 Testcontainers helpers with RAII cleanup.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use testcontainers_modules::postgres::Postgres;
use testcontainers_modules::testcontainers::core::error::TestcontainersError;
use testcontainers_modules::testcontainers::runners::AsyncRunner;
use testcontainers_modules::testcontainers::{ContainerAsync, ImageExt};
use tokio::time::timeout;
use url::Url;

/// Accepted Phase 7 PostgreSQL image pin. `ImageExt::with_tag` renders this as
/// `postgres:19.0@sha256:...`, so both the reviewed release and immutable manifest apply.
pub const PG_IMAGE_TAG: &str =
    "19.0@sha256:4ea94de574c17f0372722806c949757050fbb1cd7648410fe45d6bba275cc00e";
const READY_TIMEOUT: Duration = Duration::from_secs(90);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Running PostgreSQL 19.0 test environment.
///
/// Dropping this value stops the container (no leftover containers after success).
pub struct PostgresTestEnv {
    /// Held solely so `ContainerAsync` Drop removes the container (RAII).
    #[expect(dead_code)]
    container: ContainerAsync<Postgres>,
    admin_url: Url,
    host: String,
    port: u16,
}

impl PostgresTestEnv {
    /// Start an isolated PostgreSQL 19.0 container via Docker.
    ///
    /// Uses the standard Docker environment (`DOCKER_HOST`, CLI on `PATH`, etc.).
    /// Does not hard-code a platform-specific Docker binary path and does not reuse
    /// developer probe containers.
    ///
    /// Retries once when Docker reports no published port or the admin database is
    /// not connectable within [`READY_TIMEOUT`].
    pub async fn start() -> Result<Self> {
        match Self::start_once().await {
            Err(first_error) if retryable_start_error(&first_error) => {
                Self::start_once().await.with_context(|| {
                    format!("PostgreSQL testcontainer startup retry failed (first error: {first_error:#})")
                })
            }
            result => result,
        }
    }

    async fn start_once() -> Result<Self> {
        // Configure Postgres credentials before ImageExt wrappers like `with_tag`.
        // Keep Image::cmd `fsync=off` and raise max_connections so 100 in-flight
        // mutation retries (T114) can each hold a backend without hitting the
        // PostgreSQL default of 100 (admin pool + profile pool would overflow).
        let image = Postgres::default()
            .with_user("lewo_test")
            .with_password("lewo_test")
            .with_db_name("postgres")
            .with_tag(PG_IMAGE_TAG)
            .with_cmd(["-c", "fsync=off", "-c", "max_connections=300"]);

        let container = match timeout(READY_TIMEOUT, image.start()).await {
            Ok(Ok(container)) => container,
            Ok(Err(err)) => {
                bail!(
                    "failed to start PostgreSQL {PG_IMAGE_TAG} testcontainer: {err:#}\n\
                     Ensure Docker is available through the standard environment \
                     (`docker` on PATH and/or `DOCKER_HOST`). Integration tests do not \
                     silently skip when Docker is unavailable."
                );
            }
            Err(_) => {
                bail!(
                    "timed out after {READY_TIMEOUT:?} waiting for PostgreSQL {PG_IMAGE_TAG} \
                     testcontainer readiness. Check Docker daemon health and image pull access \
                     for `postgres:{PG_IMAGE_TAG}`."
                );
            }
        };

        let host = container.get_host().await?.to_string();
        let port = container.get_host_port_ipv4(5432).await?;

        let mut admin_url = Url::parse("postgres://localhost/postgres")?;
        let _ = admin_url.set_username("lewo_test");
        let _ = admin_url.set_password(Some("lewo_test"));
        // Prefer IPv4 loopback when Testcontainers reports localhost; WSL/Docker Desktop
        // occasionally fails IPv6 localhost connects against an IPv4-only published port.
        let connect_host = if host == "localhost" || host == "127.0.0.1" {
            "127.0.0.1"
        } else {
            host.as_str()
        };
        let _ = admin_url.set_host(Some(connect_host));
        let _ = admin_url.set_port(Some(port));
        admin_url.set_path("/postgres");

        let env = Self {
            container,
            admin_url,
            host: connect_host.to_owned(),
            port,
        };
        env.wait_until_ready().await?;
        env.assert_postgres_18_4().await?;
        Ok(env)
    }

    /// Connection URL for the admin/maintenance database (`postgres`).
    ///
    /// Callers must avoid logging the returned value; use [`Self::safe_endpoint`] instead.
    #[must_use]
    pub fn admin_database_url(&self) -> String {
        self.admin_url.to_string()
    }

    /// Redacted host/port endpoint suitable for logs.
    #[must_use]
    pub fn safe_endpoint(&self) -> String {
        format!("postgres://***@{}:{}/postgres", self.host, self.port)
    }

    /// Create an isolated database and return a guard that drops it on cleanup.
    pub async fn create_isolated_database(&self, name_prefix: &str) -> Result<IsolatedDatabase> {
        let suffix = unique_suffix();
        let db_name = format!("{}_{suffix}", sanitize_ident(name_prefix),);
        let pool = self.admin_pool().await?;
        // Identifier is sanitized to `[a-z0-9_]` only before interpolation.
        let create = format!("CREATE DATABASE \"{db_name}\"");
        sqlx::query(sqlx::AssertSqlSafe(create))
            .execute(&pool)
            .await
            .with_context(|| format!("create isolated database `{db_name}`"))?;

        let mut url = self.admin_url.clone();
        url.set_path(&format!("/{db_name}"));
        let safe_endpoint = format!("postgres://***@{}:{}/{db_name}", self.host, self.port);
        Ok(IsolatedDatabase {
            admin_url: self.admin_url.clone(),
            database_url: url,
            db_name,
            safe_endpoint,
            cleaned: false,
        })
    }

    async fn admin_pool(&self) -> Result<PgPool> {
        PgPoolOptions::new()
            .max_connections(2)
            .acquire_timeout(CONNECT_TIMEOUT)
            .connect(self.admin_url.as_str())
            .await
            .context("connect to PostgreSQL admin database")
    }

    async fn wait_until_ready(&self) -> Result<()> {
        let deadline = tokio::time::Instant::now() + READY_TIMEOUT;
        let mut last_err = None;
        while tokio::time::Instant::now() < deadline {
            match self.admin_pool().await {
                Ok(pool) => {
                    match sqlx::query_scalar::<_, i32>("SELECT 1")
                        .fetch_one(&pool)
                        .await
                    {
                        Ok(1) => return Ok(()),
                        Ok(other) => last_err = Some(format!("unexpected SELECT 1 => {other}")),
                        Err(err) => last_err = Some(err.to_string()),
                    }
                }
                Err(err) => last_err = Some(err.to_string()),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        bail!(
            "PostgreSQL {PG_IMAGE_TAG} at {} not ready within {:?}: {}",
            self.safe_endpoint(),
            READY_TIMEOUT,
            last_err.unwrap_or_else(|| "unknown error".to_owned())
        );
    }

    async fn assert_postgres_18_4(&self) -> Result<()> {
        let pool = self.admin_pool().await?;
        let version: String = sqlx::query_scalar("SELECT version()")
            .fetch_one(&pool)
            .await
            .context("SELECT version()")?;
        if !version.contains("PostgreSQL 19.0") {
            bail!("expected PostgreSQL 19.0 image tag `{PG_IMAGE_TAG}`, got version: {version}");
        }
        Ok(())
    }
}

fn retryable_start_error(error: &anyhow::Error) -> bool {
    matches!(
        error.downcast_ref::<TestcontainersError>(),
        Some(TestcontainersError::PortNotExposed { .. })
    ) || format!("{error:#}").contains("not ready within")
}

/// Isolated database created inside a [`PostgresTestEnv`].
///
/// Call [`Self::cleanup`] for deterministic database removal. Dropping
/// [`PostgresTestEnv`] stops the container and is the authoritative RAII cleanup.
pub struct IsolatedDatabase {
    admin_url: Url,
    database_url: Url,
    db_name: String,
    safe_endpoint: String,
    cleaned: bool,
}

impl IsolatedDatabase {
    /// Full connection URL. Do not log; use [`Self::safe_endpoint`].
    #[must_use]
    pub fn database_url(&self) -> String {
        self.database_url.to_string()
    }

    #[must_use]
    pub fn safe_endpoint(&self) -> &str {
        &self.safe_endpoint
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.db_name
    }

    pub async fn connect_pool(&self) -> Result<PgPool> {
        PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(CONNECT_TIMEOUT)
            .connect(self.database_url.as_str())
            .await
            .with_context(|| format!("connect to {}", self.safe_endpoint))
    }

    /// Drop this isolated database (terminates sessions first).
    pub async fn cleanup(mut self) -> Result<()> {
        drop_database(self.admin_url.as_str(), &self.db_name).await?;
        self.cleaned = true;
        Ok(())
    }
}

impl Drop for IsolatedDatabase {
    fn drop(&mut self) {
        if self.cleaned {
            return;
        }
        // Best-effort when callers forget `cleanup`; container drop remains authoritative.
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let admin_url = self.admin_url.to_string();
            let db_name = self.db_name.clone();
            handle.spawn(async move {
                let _ = drop_database(&admin_url, &db_name).await;
            });
        }
    }
}

async fn drop_database(admin_url: &str, db_name: &str) -> Result<()> {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(CONNECT_TIMEOUT)
        .connect(admin_url)
        .await?;
    let terminate = "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
         WHERE datname = $1 AND pid <> pg_backend_pid()";
    let _ = sqlx::query(terminate).bind(db_name).execute(&pool).await;
    // Identifier originates from sanitize_ident + hex suffix only.
    let drop = format!("DROP DATABASE IF EXISTS \"{db_name}\"");
    sqlx::query(sqlx::AssertSqlSafe(drop))
        .execute(&pool)
        .await?;
    Ok(())
}

fn sanitize_ident(raw: &str) -> String {
    let mut out = String::new();
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        out.push_str("db");
    }
    out.truncate(32);
    out
}

fn unique_suffix() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{nanos:x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_retries_for_missing_published_port_and_readiness_timeout() {
        let missing_port = TestcontainersError::PortNotExposed {
            id: "test-container".into(),
            port: 5432.into(),
        };
        assert!(retryable_start_error(&missing_port.into()));
        assert!(retryable_start_error(&anyhow::anyhow!(
            "PostgreSQL not ready within 90s"
        )));
        assert!(!retryable_start_error(&anyhow::anyhow!(
            "failed to start PostgreSQL testcontainer: Docker permission denied"
        )));
    }
}
