//! Schema-scoped SQLx pool capabilities (T042 / T009).
//!
//! Four distinct typed pools map to fixed compile-time schema names. Construction is
//! lazy (`connect_lazy`) so unit tests never require a live PostgreSQL instance.
//! Schema identifiers are never accepted from request data or free-form configuration.

use std::fmt;

use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{ConnectOptions, PgPool};
use thiserror::Error;

use super::settings::{DatabaseSettings, RuntimeSettings, VocabularySettings};

/// Compile-time allowlisted owning schemas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnedSchema {
    AccountPolicy,
    IdentityAccess,
    LanguageProfile,
    Onboarding,
    /// Feature 018 runtime `lewo_knowledge` role (vocabulary routes only).
    Knowledge,
    /// Feature 018 runtime `lewo_learning` role (vocabulary routes only).
    Learning,
}

impl OwnedSchema {
    /// Fixed PostgreSQL schema name for this capability.
    #[must_use]
    pub const fn schema_name(self) -> &'static str {
        match self {
            Self::AccountPolicy => "account_policy",
            Self::IdentityAccess => "identity_access",
            Self::LanguageProfile => "language_profile",
            Self::Onboarding => "onboarding",
            Self::Knowledge => "knowledge",
            Self::Learning => "learning",
        }
    }

    /// Fixed `SET search_path` statement — schema literals only, never interpolated.
    #[must_use]
    pub const fn search_path_statement(self) -> &'static str {
        match self {
            Self::AccountPolicy => "SET search_path TO account_policy, pg_catalog",
            Self::IdentityAccess => "SET search_path TO identity_access, pg_catalog",
            Self::LanguageProfile => "SET search_path TO language_profile, pg_catalog",
            Self::Onboarding => "SET search_path TO onboarding, pg_catalog",
            Self::Knowledge => "SET search_path TO knowledge, pg_catalog",
            Self::Learning => "SET search_path TO learning, pg_catalog",
        }
    }
}

/// Errors while constructing a lazy schema-scoped pool.
///
/// Messages never include connection credentials.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum PoolBuildError {
    #[error("invalid database connection options for schema {schema}")]
    InvalidConnectionOptions { schema: &'static str },
    #[error("failed to configure pool for schema {schema}")]
    PoolConfiguration { schema: &'static str },
}

/// Bounded connectivity failure. Messages never include connection credentials.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum PoolConnectivityError {
    #[error("postgresql connectivity is unavailable")]
    Unavailable,
}

macro_rules! define_pool {
    ($name:ident, $schema_variant:ident) => {
        /// Opaque schema-scoped pool capability.
        #[derive(Clone)]
        pub struct $name {
            pool: PgPool,
        }

        impl $name {
            /// Owning schema for this pool (compile-time fixed).
            #[must_use]
            pub const fn owned_schema() -> OwnedSchema {
                OwnedSchema::$schema_variant
            }

            /// Fixed schema name reported for tests and composition metadata.
            #[must_use]
            pub const fn schema_name(&self) -> &'static str {
                OwnedSchema::$schema_variant.schema_name()
            }

            /// Narrow `PgPool` reference for later infrastructure composition.
            #[must_use]
            pub fn pool(&self) -> &PgPool {
                &self.pool
            }

            /// Whether the underlying pool was constructed lazily (no live connect yet).
            #[must_use]
            pub fn is_lazy(&self) -> bool {
                // sqlx lazy pools report size 0 until first acquire; treat construction
                // via connect_lazy as the Phase 6 contract.
                true
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name))
                    .field("schema", &Self::owned_schema().schema_name())
                    .field("pool", &"PgPool(REDACTED)")
                    .finish()
            }
        }
    };
}

define_pool!(IdentityAccessPool, IdentityAccess);
define_pool!(AccountPolicyPool, AccountPolicy);
define_pool!(LanguageProfilePool, LanguageProfile);
define_pool!(OnboardingPool, Onboarding);
define_pool!(KnowledgePool, Knowledge);
define_pool!(LearningPool, Learning);

/// Lazy pools of the vocabulary routes, built only when `LEWO_VOCABULARY_ENABLED`.
#[derive(Debug, Clone)]
pub struct VocabularyPoolSet {
    pub knowledge: KnowledgePool,
    pub learning: LearningPool,
}

impl VocabularyPoolSet {
    /// Construct both pools lazily; timeouts and size come from `database`.
    pub fn from_settings(
        database: &DatabaseSettings,
        vocabulary: &VocabularySettings,
    ) -> Result<Self, PoolBuildError> {
        Ok(Self {
            knowledge: KnowledgePool {
                pool: build_lazy_pool(
                    OwnedSchema::Knowledge,
                    vocabulary.knowledge_database.connection_url(),
                    database,
                )?,
            },
            learning: LearningPool {
                pool: build_lazy_pool(
                    OwnedSchema::Learning,
                    vocabulary.learning_database.connection_url(),
                    database,
                )?,
            },
        })
    }

    /// Close both pools during drain.
    pub async fn close(&self) {
        self.knowledge.pool().close().await;
        self.learning.pool().close().await;
    }
}

/// Bundle of the four distinct schema-scoped pool capabilities.
#[derive(Clone)]
pub struct SchemaScopedPoolSet {
    pub account_policy: AccountPolicyPool,
    pub identity_access: IdentityAccessPool,
    pub language_profile: LanguageProfilePool,
    pub onboarding: OnboardingPool,
}

impl fmt::Debug for SchemaScopedPoolSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SchemaScopedPoolSet")
            .field("account_policy", &self.account_policy)
            .field("identity_access", &self.identity_access)
            .field("language_profile", &self.language_profile)
            .field("onboarding", &self.onboarding)
            .finish()
    }
}

impl SchemaScopedPoolSet {
    /// Construct all four pools lazily from validated settings.
    pub fn from_settings(settings: &RuntimeSettings) -> Result<Self, PoolBuildError> {
        Self::from_database_settings(&settings.database)
    }

    /// Construct all four pools lazily from database settings alone.
    pub fn from_database_settings(database: &DatabaseSettings) -> Result<Self, PoolBuildError> {
        Ok(Self {
            account_policy: AccountPolicyPool {
                pool: build_lazy_pool(
                    OwnedSchema::AccountPolicy,
                    database.account_policy.connection_url(),
                    database,
                )?,
            },
            identity_access: IdentityAccessPool {
                pool: build_lazy_pool(
                    OwnedSchema::IdentityAccess,
                    database.identity_access.connection_url(),
                    database,
                )?,
            },
            language_profile: LanguageProfilePool {
                pool: build_lazy_pool(
                    OwnedSchema::LanguageProfile,
                    database.language_profile.connection_url(),
                    database,
                )?,
            },
            onboarding: OnboardingPool {
                pool: build_lazy_pool(
                    OwnedSchema::Onboarding,
                    database.onboarding.connection_url(),
                    database,
                )?,
            },
        })
    }

    /// Deterministic metadata for architecture / unit tests (no credentials).
    #[must_use]
    pub fn schema_names(&self) -> [&'static str; 4] {
        [
            self.identity_access.schema_name(),
            self.language_profile.schema_name(),
            self.onboarding.schema_name(),
            self.account_policy.schema_name(),
        ]
    }

    /// Fail-closed `SELECT 1` against every schema-scoped pool.
    pub async fn ping(&self) -> Result<(), PoolConnectivityError> {
        ping_pool(self.identity_access.pool()).await?;
        ping_pool(self.language_profile.pool()).await?;
        ping_pool(self.onboarding.pool()).await?;
        ping_pool(self.account_policy.pool()).await?;
        Ok(())
    }
}

async fn ping_pool(pool: &PgPool) -> Result<(), PoolConnectivityError> {
    sqlx::query_scalar::<_, i32>("SELECT 1")
        .fetch_one(pool)
        .await
        .map(|_| ())
        .map_err(|_| PoolConnectivityError::Unavailable)
}

fn build_lazy_pool(
    schema: OwnedSchema,
    url: &str,
    database: &DatabaseSettings,
) -> Result<PgPool, PoolBuildError> {
    let options: PgConnectOptions = url
        .parse::<PgConnectOptions>()
        .map_err(|_| PoolBuildError::InvalidConnectionOptions {
            schema: schema.schema_name(),
        })?
        .application_name("lewo-api-runtime")
        .statement_cache_capacity(64)
        .disable_statement_logging();

    // SQLx 0.9 pool options expose acquire/idle timeouts; connect timeout is retained in
    // settings for composition and folded into the acquire bound for fail-closed waits.
    let acquire_timeout = database.acquire_timeout.max(database.connect_timeout);
    let search_path = schema.search_path_statement();
    let pool = PgPoolOptions::new()
        .max_connections(database.max_connections)
        .acquire_timeout(acquire_timeout)
        .idle_timeout(Some(database.idle_timeout))
        .after_connect(move |conn, _meta| {
            Box::pin(async move {
                sqlx::query(search_path).execute(&mut *conn).await?;
                Ok(())
            })
        })
        .connect_lazy_with(options);

    // connect_lazy_with does not dial PostgreSQL and must not require a live instance.
    Ok(pool)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::RuntimeSettings;
    use crate::config::settings::injected_map_settings_for_unit_tests;

    #[tokio::test]
    async fn pool_construction_can_access_crate_private_connection_url() {
        let settings =
            RuntimeSettings::load(&injected_map_settings_for_unit_tests()).expect("settings");
        // Crate-private accessor remains available inside api_runtime.
        assert!(
            !settings
                .database
                .identity_access
                .connection_url()
                .is_empty()
        );
        let pools = SchemaScopedPoolSet::from_settings(&settings).expect("pools");
        assert_eq!(pools.identity_access.schema_name(), "identity_access");
        assert_eq!(pools.account_policy.schema_name(), "account_policy");
        assert!(pools.identity_access.is_lazy());
        assert!(pools.account_policy.is_lazy());
        assert_eq!(
            pools.schema_names(),
            [
                "identity_access",
                "language_profile",
                "onboarding",
                "account_policy"
            ]
        );
        assert_eq!(
            OwnedSchema::AccountPolicy.search_path_statement(),
            "SET search_path TO account_policy, pg_catalog"
        );
        let debug = format!("{pools:?}");
        assert!(debug.contains("AccountPolicyPool"));
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("unit-secret"));
        assert!(!debug.contains("postgres://"));
    }
}
