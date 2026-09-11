//! Full-composition readiness probes (T275).
//!
//! Implements [`crate::http::health::FullReadinessChecks`] through module-owned
//! public facades, schema-scoped pools, and the reviewed migration ledger. Does
//! not contact a policy-principal producer. Final HTTP wiring remains T277.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use identity_access::interface::firebase_verifier::{
    FirebaseSigningKeyHealth, FirebaseSigningKeyReadiness, FirebaseVerifierSettings,
};
use identity_access::interface::identity_runtime::IdentityRuntime;
use language_profile::interface::catalogue_runtime::{CatalogueHealth, CatalogueRuntime};
use language_profile::interface::profile_runtime::validate_operation_digest_key_material;
use onboarding::interface::event_ingestion::validate_event_digest_key_material;
use onboarding::interface::timing_anchor::validate_timing_anchor_key_material;
use shared_kernel::ServerClock;
use sqlx::PgPool;

use super::migrate::reviewed_migration_ledger_matches_expected;
use crate::config::{RuntimeSettings, SchemaScopedPoolSet, load_hmac_secret_bytes};
use crate::http::health::FullReadinessChecks;

/// Production full-readiness probes for T277 to attach to `/ready`.
pub struct ModuleOwnedFullReadiness {
    settings: RuntimeSettings,
    pools: SchemaScopedPoolSet,
    migration_ledger: PgPool,
    firebase_signing_keys: Arc<dyn FirebaseSigningKeyReadiness>,
    catalogue: CatalogueRuntime,
    identity: IdentityRuntime,
    clock: Arc<dyn ServerClock + Send + Sync>,
}

impl fmt::Debug for ModuleOwnedFullReadiness {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ModuleOwnedFullReadiness")
            .field("pools", &self.pools)
            .field("firebase_signing_keys", &"FirebaseSigningKeyReadiness")
            .field("identity", &"IdentityRuntime(REDACTED)")
            .finish_non_exhaustive()
    }
}

impl ModuleOwnedFullReadiness {
    /// Construct probes from already-validated composition inputs.
    #[must_use]
    pub fn new(
        settings: RuntimeSettings,
        pools: SchemaScopedPoolSet,
        migration_ledger: PgPool,
        firebase_signing_keys: Arc<dyn FirebaseSigningKeyReadiness>,
        catalogue: CatalogueRuntime,
        identity: IdentityRuntime,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Self {
        Self {
            settings,
            pools,
            migration_ledger,
            firebase_signing_keys,
            catalogue,
            identity,
            clock,
        }
    }
}

#[async_trait]
impl FullReadinessChecks for ModuleOwnedFullReadiness {
    async fn validated_config(&self) -> bool {
        if FirebaseVerifierSettings::new(
            self.settings.firebase_trust.project_id.clone(),
            self.settings.firebase_trust.issuer_url.as_str().to_owned(),
            self.settings
                .firebase_trust
                .certificates_url
                .as_str()
                .to_owned(),
        )
        .is_err()
        {
            return false;
        }
        self.settings
            .key_material
            .hmac_paths()
            .into_iter()
            .all(|path| path.is_file())
    }

    async fn postgres_connectivity(&self) -> bool {
        self.pools.ping().await.is_ok()
    }

    async fn expected_migration_version(&self) -> bool {
        reviewed_migration_ledger_matches_expected(&self.migration_ledger)
            .await
            .is_ok()
    }

    async fn firebase_signing_keys(&self) -> bool {
        matches!(
            self.firebase_signing_keys.signing_key_health().await,
            FirebaseSigningKeyHealth::Ready
        )
    }

    async fn active_catalogue(&self) -> bool {
        matches!(
            self.catalogue.catalogue_health().await,
            CatalogueHealth::Ready
        )
    }

    async fn purpose_separated_key_material(&self) -> bool {
        if load_hmac_secret_bytes(&self.settings.key_material.deleted_identity_hmac_path).is_err() {
            return false;
        }
        let operation =
            match load_hmac_secret_bytes(&self.settings.key_material.operation_digest_hmac_path) {
                Ok(bytes) => bytes,
                Err(_) => return false,
            };
        let event = match load_hmac_secret_bytes(&self.settings.key_material.event_digest_hmac_path)
        {
            Ok(bytes) => bytes,
            Err(_) => return false,
        };
        let timing =
            match load_hmac_secret_bytes(&self.settings.key_material.timing_anchor_hmac_path) {
                Ok(bytes) => bytes,
                Err(_) => return false,
            };
        if self.identity.validate_tombstone_coverage().await.is_err() {
            return false;
        }
        if validate_operation_digest_key_material(operation, Arc::clone(&self.clock)).is_err() {
            return false;
        }
        if validate_event_digest_key_material(event, Arc::clone(&self.clock)).is_err() {
            return false;
        }
        validate_timing_anchor_key_material(timing, Arc::clone(&self.clock)).is_ok()
    }
}
