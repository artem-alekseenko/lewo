//! Module-owned construction boundary for profile authorization, mutation, read,
//! compaction, and the public outbox protocol.
//!
//! Cross-crate composition and PostgreSQL acceptance tests can supply a prepared
//! `language_profile` capability pool without importing this module's private
//! infrastructure namespace. Application services remain SQLx-free.

use std::sync::Arc;

use shared_kernel::{ServerClock, ServerInstant};
use sqlx::PgPool;
use thiserror::Error;

use crate::application::audit_policy::ProfileAuditPolicy;
use crate::application::authorize_profile_operation::AuthorizeProfileOperation;
use crate::application::compact_operations::{
    CompactOperations, DEFAULT_FULL_OPERATION_RETENTION_MICROS,
};
use crate::application::mutate_language_profile::MutateLanguageProfile;
use crate::application::profile_outbox::{
    DEFAULT_CLAIM_LEASE_MICROS, DEFAULT_MAX_DELIVERY_ATTEMPTS, ProfileOutbox,
};
use crate::application::read_language_profile::ReadLanguageProfile;
use crate::application::read_language_set_version::ReadLanguageSetVersion;
use crate::infrastructure::crypto::operation_digest::{
    ActiveOperationDigestKey, DigestKeyMaterial, DigestKeyPurpose,
    OPERATION_DIGEST_ENCODING_VERSION, OperationDigest, OperationDigestKeyRing,
};
use crate::infrastructure::repositories::mutate_language_profile_adapter::SqlxProfileMutationSessionFactory;
use crate::infrastructure::repositories::operation_repository::SqlxOperationRepository;
use crate::infrastructure::repositories::profile_audit_repository::SqlxProfileAuditRepository;
use crate::infrastructure::repositories::profile_outbox_adapter::SqlxProfileOutboxStore;
use crate::infrastructure::repositories::profile_repository::SqlxProfileRepository;
use crate::infrastructure::repositories::read_language_profile_adapter::SqlxLanguageProfileReadRepository;
use crate::interface::catalogue_runtime::catalogue_repository;

const DAY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;
const PROFILE_AUDIT_RULE_VERSION: &str = "profile-audit-v1";

/// Bounded construction failure. Adapter, digest, and credential details are omitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileRuntimeError {
    #[error("profile runtime configuration is invalid")]
    InvalidConfiguration,
}

/// Profile authorization/mutation/read/compaction/outbox facade with private adapter construction.
#[derive(Clone)]
pub struct ProfileRuntime {
    authorize: AuthorizeProfileOperation,
    mutate: MutateLanguageProfile,
    read: ReadLanguageProfile,
    read_set_version: ReadLanguageSetVersion,
    compact: CompactOperations,
    outbox: ProfileOutbox,
}

impl ProfileRuntime {
    /// Construct the module facade from a prepared profile-capability pool.
    ///
    /// `digest_secret` is purpose-separated HMAC material for the profile-operation
    /// key family. The injected clock governs active-key coverage; callers that
    /// persist operations with PostgreSQL `clock_timestamp()` MUST supply a clock
    /// aligned with that server time.
    pub fn new(
        pool: PgPool,
        digest_secret: Vec<u8>,
        clock: Arc<dyn ServerClock + Send + Sync>,
    ) -> Result<Self, ProfileRuntimeError> {
        let digest = operation_digest(digest_secret, Arc::clone(&clock))?;
        let profiles = SqlxProfileRepository::new(pool.clone());
        let operations = SqlxOperationRepository::new(pool.clone(), digest);
        let audit = Arc::new(SqlxProfileAuditRepository::new(pool.clone()));
        let audit_policy = ProfileAuditPolicy::new(audit, PROFILE_AUDIT_RULE_VERSION)
            .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
        let catalogues = catalogue_repository(pool.clone());
        let authorize = AuthorizeProfileOperation::new(
            Arc::new(profiles.clone()),
            Arc::new(operations.clone()),
            audit_policy.clone(),
        );
        let compact = CompactOperations::new(
            Arc::new(operations.clone()),
            audit_policy.clone(),
            Arc::clone(&clock),
            DEFAULT_FULL_OPERATION_RETENTION_MICROS,
        )
        .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
        let mutate = MutateLanguageProfile::new(
            Arc::new(SqlxProfileMutationSessionFactory::new(
                pool.clone(),
                operations,
                profiles,
            )),
            Arc::clone(&catalogues),
            audit_policy,
        );
        let read_repository = Arc::new(SqlxLanguageProfileReadRepository::new(pool.clone()));
        let read_set_version =
            ReadLanguageSetVersion::new(read_repository.clone(), Arc::clone(&catalogues));
        let read = ReadLanguageProfile::new(read_repository, catalogues);
        let outbox = ProfileOutbox::new(
            Arc::new(SqlxProfileOutboxStore::new(pool)),
            DEFAULT_MAX_DELIVERY_ATTEMPTS,
            DEFAULT_CLAIM_LEASE_MICROS,
        )
        .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
        Ok(Self {
            authorize,
            mutate,
            read,
            read_set_version,
            compact,
            outbox,
        })
    }

    /// Profile-operation authorization use case (creates or reads the stable binding).
    #[must_use]
    pub fn authorize_profile_operation(&self) -> AuthorizeProfileOperation {
        self.authorize.clone()
    }

    /// Profile mutation use case.
    #[must_use]
    pub fn mutate_language_profile(&self) -> MutateLanguageProfile {
        self.mutate.clone()
    }

    /// Owner-scoped profile read use case.
    #[must_use]
    pub fn read_language_profile(&self) -> ReadLanguageProfile {
        self.read.clone()
    }

    /// Owner-scoped read of one accepted `LanguageSet`, active or not.
    #[must_use]
    pub fn read_language_set_version(&self) -> ReadLanguageSetVersion {
        self.read_set_version.clone()
    }

    /// Full-operation compaction use case. Callers stay on the application surface.
    #[must_use]
    pub fn compact_operations(&self) -> CompactOperations {
        self.compact.clone()
    }

    /// Public profile-outbox claim/ack/release/retry/watermark use case.
    #[must_use]
    pub fn profile_outbox(&self) -> ProfileOutbox {
        self.outbox.clone()
    }
}

/// Fail closed unless purpose-separated profile-operation HMAC material is currently usable.
pub fn validate_operation_digest_key_material(
    secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<(), ProfileRuntimeError> {
    let digest = operation_digest(secret, Arc::clone(&clock))?;
    let now = clock.now().as_unix_micros();
    let required = ServerInstant::from_unix_micros(
        now.checked_add(1_000_000)
            .ok_or(ProfileRuntimeError::InvalidConfiguration)?,
    );
    digest
        .ensure_active_signing_coverage(required)
        .map_err(|_| ProfileRuntimeError::InvalidConfiguration)
}

fn operation_digest(
    digest_secret: Vec<u8>,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<OperationDigest, ProfileRuntimeError> {
    let now = clock.now().as_unix_micros();
    let sign_from = now
        .checked_sub(DAY_MICROS)
        .ok_or(ProfileRuntimeError::InvalidConfiguration)?;
    let sign_until = now
        .checked_add(8 * DAY_MICROS)
        .ok_or(ProfileRuntimeError::InvalidConfiguration)?;
    let verify_until = now
        .checked_add(9 * DAY_MICROS)
        .ok_or(ProfileRuntimeError::InvalidConfiguration)?;
    let material = DigestKeyMaterial::new(
        DigestKeyPurpose::profile_operation(),
        OPERATION_DIGEST_ENCODING_VERSION,
        digest_secret,
    )
    .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
    let active = ActiveOperationDigestKey::new(
        material,
        ServerInstant::from_unix_micros(sign_from),
        ServerInstant::from_unix_micros(sign_until),
        ServerInstant::from_unix_micros(verify_until),
    )
    .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
    let key_ring = OperationDigestKeyRing::new(active, Vec::new())
        .map_err(|_| ProfileRuntimeError::InvalidConfiguration)?;
    Ok(OperationDigest::new(key_ring, clock))
}
