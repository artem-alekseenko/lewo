//! Module-owned construction boundary for account policy.
//!
//! Cross-crate composition can supply a prepared `account_policy` capability pool
//! and the public identity_access [`ProvisionPolicyPrincipal`] port without importing
//! this module's private infrastructure namespace. Secrets and SQL remain private.
//! Policy principals are written only through that provision port (FR-008, ADR-0001).

pub use crate::application::{
    DocumentMode, DocumentRegistryStatus, REQUIRED_DOCUMENT_PURPOSES, RegistryEntry,
};
use crate::application::{
    Mutation, PolicyError, PolicyRetryClass, PolicyState, SynchronizePolicy,
    document_origin::DocumentOriginBinding,
    rights::{CleanupRetention, CleanupRetentionError, PolicyDataRights},
};
use crate::infrastructure::{digest::PrincipalDigest, repository::Repository};
use async_trait::async_trait;
use identity_access::application::ports::{ProvisionPolicyPrincipal, VerifiedExternalPrincipal};
use shared_kernel::ServerClock;
use sqlx::PgPool;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Closed public outcome of one account-policy synchronization.
///
/// Metric and log codes stay on this set. Raw subjects, email, tokens, evidence,
/// SQL text, and key material are not representable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PolicySyncOutcome {
    Eligible,
    ConsentRequired,
    SubscriptionRequired,
    PolicyUnavailable,
    InvalidRequest,
    OperationConflict,
    SynchronizationFailure,
}

impl PolicySyncOutcome {
    #[must_use]
    pub fn from_result(result: &Result<PolicyState, PolicyError>) -> Self {
        match result {
            Ok(state) => match state.state {
                "eligible" => Self::Eligible,
                "consent_required" => Self::ConsentRequired,
                "subscription_required" => Self::SubscriptionRequired,
                "policy_unavailable" => Self::PolicyUnavailable,
                _ => Self::SynchronizationFailure,
            },
            Err(PolicyError::InvalidRequest) => Self::InvalidRequest,
            Err(PolicyError::Conflict) => Self::OperationConflict,
            Err(PolicyError::Unavailable) => Self::SynchronizationFailure,
        }
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Eligible => "eligible",
            Self::ConsentRequired => "consent_required",
            Self::SubscriptionRequired => "subscription_required",
            Self::PolicyUnavailable => "policy_unavailable",
            Self::InvalidRequest => "invalid_request",
            Self::OperationConflict => "operation_conflict",
            Self::SynchronizationFailure => "synchronization_failure",
        }
    }

    /// Code consumed by the existing consecutive-sync and failure-rate alerts.
    ///
    /// Public `policy_unavailable` decisions and port failures both count as sync
    /// failures. Successful decisions and client conflicts reset the streak.
    #[must_use]
    pub const fn alert_result_code(self) -> &'static str {
        match self {
            Self::PolicyUnavailable | Self::SynchronizationFailure => "synchronization_failure",
            other => other.as_str(),
        }
    }
}

/// Bounded sync observation: outcome, retry class, and latency only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PolicySyncSignal {
    outcome: PolicySyncOutcome,
    retry: PolicyRetryClass,
    latency: Duration,
}

impl PolicySyncSignal {
    #[must_use]
    pub fn from_result(
        result: &Result<PolicyState, PolicyError>,
        retry: PolicyRetryClass,
        latency: Duration,
    ) -> Self {
        Self {
            outcome: PolicySyncOutcome::from_result(result),
            retry,
            latency,
        }
    }

    #[must_use]
    pub const fn outcome(self) -> PolicySyncOutcome {
        self.outcome
    }

    #[must_use]
    pub const fn retry_class(self) -> PolicyRetryClass {
        self.retry
    }

    #[must_use]
    pub const fn latency(self) -> Duration {
        self.latency
    }
}

/// Process adapter for bounded account-policy telemetry. Implementations must
/// record only [`PolicySyncSignal`] and must not accept principal material.
pub trait PolicyTelemetrySink: Send + Sync {
    fn record_policy_sync(&self, signal: PolicySyncSignal);
}

struct NoopPolicyTelemetry;

impl PolicyTelemetrySink for NoopPolicyTelemetry {
    fn record_policy_sync(&self, _signal: PolicySyncSignal) {}
}

/// Answers whether the document registry is valid now (033 FR-007).
#[async_trait]
pub trait DocumentRegistryCheck: Send + Sync {
    /// Registry validity under the runtime's document origin, at the store clock.
    /// A store failure is [`PolicyError::Unavailable`], never a valid registry.
    async fn document_registry(&self) -> Result<DocumentRegistryStatus, PolicyError>;
}

/// Account-policy facade with private adapter and digest construction.
#[derive(Clone)]
pub struct AccountPolicyRuntime {
    digest: PrincipalDigest,
    sync: Arc<SynchronizePolicy>,
    repository: Arc<Repository>,
    telemetry: Arc<dyn PolicyTelemetrySink>,
}

impl fmt::Debug for AccountPolicyRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountPolicyRuntime")
            .field("digest", &self.digest)
            .field("sync", &"SynchronizePolicy(REDACTED)")
            .field("repository", &"Repository(REDACTED)")
            .field("telemetry", &"PolicyTelemetrySink(REDACTED)")
            .finish()
    }
}

impl AccountPolicyRuntime {
    /// Construct the module facade from a prepared account-policy capability pool.
    ///
    /// `secret` is purpose-separated HMAC material derived from protected
    /// operation-digest key material. `provisioner` MUST be the public
    /// identity_access provisioning port; this module never writes identity
    /// tables directly.
    pub fn new(
        pool: PgPool,
        secret: Vec<u8>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
    ) -> Result<Self, PolicyError> {
        Self::with_document_origin(
            pool,
            secret,
            provisioner,
            DocumentOriginBinding::production(),
        )
    }

    /// Same facade as [`Self::new`], selecting documents with `binding`'s source pattern.
    ///
    /// The binding is process configuration. Request fields are not accepted here.
    pub fn with_document_origin(
        pool: PgPool,
        secret: Vec<u8>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
        binding: DocumentOriginBinding,
    ) -> Result<Self, PolicyError> {
        Self::with_document_mode(pool, secret, provisioner, binding, DocumentMode::Required)
    }

    /// Same facade as [`Self::with_document_origin`], with the document requirement
    /// fixed to `mode` for the runtime's lifetime. [`DocumentMode::NotRequired`] is
    /// the closed-preview mode of FR-006; process configuration selects it.
    pub fn with_document_mode(
        pool: PgPool,
        secret: Vec<u8>,
        provisioner: Arc<dyn ProvisionPolicyPrincipal>,
        binding: DocumentOriginBinding,
        mode: DocumentMode,
    ) -> Result<Self, PolicyError> {
        let repository = Arc::new(Repository::new(pool, binding.source_pattern()));
        Ok(Self {
            digest: PrincipalDigest::new(secret)?,
            sync: Arc::new(SynchronizePolicy::with_document_mode(
                repository.clone(),
                provisioner,
                mode,
            )),
            repository,
            telemetry: Arc::new(NoopPolicyTelemetry),
        })
    }

    /// Document requirement chosen when this runtime was built.
    #[must_use]
    pub fn document_mode(&self) -> DocumentMode {
        self.sync.document_mode()
    }

    /// Install the process telemetry sink. The sink receives a closed signal only.
    #[must_use]
    pub fn with_telemetry(mut self, telemetry: Arc<dyn PolicyTelemetrySink>) -> Self {
        self.telemetry = telemetry;
        self
    }

    /// Synchronize durable policy for a verified principal through owned schema and
    /// the injected provision port. Raw issuer/subject never leave the digest encoder.
    /// Bounded outcome, retry class, and latency are recorded after the decision.
    pub async fn synchronize(
        &self,
        principal: &VerifiedExternalPrincipal,
        mutation: Option<(&str, Mutation)>,
    ) -> Result<PolicyState, PolicyError> {
        let started = Instant::now();
        let identity = principal.external_identity();
        let key = match self
            .digest
            .key(identity.issuer().as_str(), identity.subject().as_str())
        {
            Ok(key) => key,
            Err(error) => {
                let failure = Err(error);
                self.record_sync(&failure, PolicyRetryClass::None, started.elapsed());
                return Err(error);
            }
        };
        let observed = self.sync.execute_observed(&key, principal, mutation).await;
        self.record_sync(&observed.result, observed.retry, started.elapsed());
        observed.result
    }

    fn record_sync(
        &self,
        result: &Result<PolicyState, PolicyError>,
        retry: PolicyRetryClass,
        latency: Duration,
    ) {
        self.telemetry
            .record_policy_sync(PolicySyncSignal::from_result(result, retry, latency));
    }
}

#[async_trait]
impl DocumentRegistryCheck for AccountPolicyRuntime {
    async fn document_registry(&self) -> Result<DocumentRegistryStatus, PolicyError> {
        self.repository.document_registry().await
    }
}

/// Construct owner export/deletion for authorized platform data-rights orchestration.
#[must_use]
pub fn data_rights(pool: PgPool) -> PolicyDataRights {
    PolicyDataRights::new(Arc::new(Repository::production(pool)))
}

/// Construct time-based security-audit cleanup. Evidence is never expired here.
pub fn cleanup_retention(
    pool: PgPool,
    clock: Arc<dyn ServerClock + Send + Sync>,
    security_audit_retention_micros: i64,
) -> Result<CleanupRetention, CleanupRetentionError> {
    CleanupRetention::new(
        Arc::new(Repository::production(pool)),
        clock,
        security_audit_retention_micros,
    )
}

pub async fn administer(
    pool: &PgPool,
    secret: Vec<u8>,
    operator: &str,
    command: crate::application::admin::AdminCommand,
) -> Result<serde_json::Value, PolicyError> {
    administer_with_binding(
        pool,
        secret,
        operator,
        DocumentOriginBinding::production(),
        command,
    )
    .await
}

/// Admin digest issuer comes only from `binding`, never from argv or a request.
pub async fn administer_with_binding(
    pool: &PgPool,
    secret: Vec<u8>,
    operator: &str,
    binding: DocumentOriginBinding,
    command: crate::application::admin::AdminCommand,
) -> Result<serde_json::Value, PolicyError> {
    crate::infrastructure::admin::execute(pool, secret, operator, binding.admin_issuer(), command)
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use identity_access::application::ports::{
        ProvisionPolicyPrincipalCommand, ProvisionPolicyPrincipalError,
        ProvisionPolicyPrincipalResult,
    };
    use sqlx::postgres::PgPoolOptions;

    const SECRET: [u8; 32] = [0x5a; 32];

    struct ClosedProvisioner;

    #[async_trait]
    impl ProvisionPolicyPrincipal for ClosedProvisioner {
        async fn provision(
            &self,
            _command: ProvisionPolicyPrincipalCommand,
        ) -> Result<ProvisionPolicyPrincipalResult, ProvisionPolicyPrincipalError> {
            Err(ProvisionPolicyPrincipalError::RepositoryUnavailable)
        }
    }

    fn lazy_pool() -> PgPool {
        PgPoolOptions::new()
            .max_connections(1)
            .connect_lazy("postgres://account-policy-runtime-test")
            .expect("lazy pool")
    }

    #[tokio::test]
    async fn runtime_constructs_from_owned_pool_and_public_provision_port() {
        let runtime =
            AccountPolicyRuntime::new(lazy_pool(), SECRET.to_vec(), Arc::new(ClosedProvisioner))
                .expect("runtime");
        let rendered = format!("{runtime:?}");
        assert!(rendered.contains("AccountPolicyRuntime"));
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.to_ascii_lowercase().contains("5a5a5a"));
        assert!(!rendered.contains(&hex::encode(SECRET)));
    }

    #[tokio::test]
    async fn existing_constructors_require_documents_and_the_mode_is_chosen_at_build() {
        let new =
            AccountPolicyRuntime::new(lazy_pool(), SECRET.to_vec(), Arc::new(ClosedProvisioner))
                .expect("new");
        assert_eq!(new.document_mode(), DocumentMode::Required);
        let origin = AccountPolicyRuntime::with_document_origin(
            lazy_pool(),
            SECRET.to_vec(),
            Arc::new(ClosedProvisioner),
            DocumentOriginBinding::production(),
        )
        .expect("with origin");
        assert_eq!(origin.document_mode(), DocumentMode::Required);
        let preview = AccountPolicyRuntime::with_document_mode(
            lazy_pool(),
            SECRET.to_vec(),
            Arc::new(ClosedProvisioner),
            DocumentOriginBinding::production(),
            DocumentMode::NotRequired,
        )
        .expect("without documents");
        assert_eq!(preview.document_mode(), DocumentMode::NotRequired);
        assert!(matches!(
            AccountPolicyRuntime::with_document_mode(
                lazy_pool(),
                b"too-short-secret".to_vec(),
                Arc::new(ClosedProvisioner),
                DocumentOriginBinding::production(),
                DocumentMode::NotRequired,
            ),
            Err(PolicyError::Unavailable)
        ));
    }

    #[tokio::test]
    async fn runtime_rejects_invalid_digest_secret_without_echoing_bytes() {
        let secret = b"too-short-secret".to_vec();
        let error =
            AccountPolicyRuntime::new(lazy_pool(), secret.clone(), Arc::new(ClosedProvisioner))
                .expect_err("short secret");
        assert!(matches!(error, PolicyError::Unavailable));
        let rendered = format!("{error:?} {error}");
        let secret_text = std::str::from_utf8(&secret).expect("ascii secret");
        assert!(!rendered.contains(secret_text));
    }

    struct FixedClock;

    impl ServerClock for FixedClock {
        fn now(&self) -> shared_kernel::ServerInstant {
            shared_kernel::ServerInstant::from_unix_micros(1)
        }
    }

    #[tokio::test]
    async fn rights_constructors_redact_store_details_and_reject_invalid_horizon() {
        let rights = data_rights(lazy_pool());
        let cleanup = cleanup_retention(
            lazy_pool(),
            Arc::new(FixedClock),
            crate::application::rights::DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
        )
        .expect("cleanup");
        let rendered = format!("{rights:?} {cleanup:?}");
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains("postgres://"));
        assert!(!rendered.contains("fixture-secret"));
        assert_eq!(
            cleanup_retention(lazy_pool(), Arc::new(FixedClock), 0).err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
    }

    fn rich_state(state: &'static str) -> PolicyState {
        PolicyState {
            state,
            email_verified: true,
            documents: vec![crate::application::Document {
                purpose: "terms".to_owned(),
                version: "terms-v1".to_owned(),
                digest: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
                    .to_owned(),
                locale: "en".to_owned(),
                source: "https://lewo.app/legal/terms".to_owned(),
                required: true,
            }],
            adult_confirmed: true,
            analytics: false,
            marketing: false,
        }
    }

    fn assert_signal_has_no_sensitive_material(rendered: &str) {
        let lowered = rendered.to_ascii_lowercase();
        for needle in [
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "https://lewo.app/legal/terms",
            "subject",
            "email",
            "token",
            "password",
            "fingerprint",
            "bearer",
            "select ",
            "insert ",
            "5a5a5a",
        ] {
            assert!(
                !lowered.contains(needle),
                "{needle} leaked into telemetry: {rendered}"
            );
        }
    }

    #[test]
    fn sync_signal_is_bounded_and_drops_evidence_payloads() {
        let eligible = PolicySyncSignal::from_result(
            &Ok(rich_state("eligible")),
            PolicyRetryClass::Applied,
            Duration::from_millis(12),
        );
        assert_eq!(eligible.outcome(), PolicySyncOutcome::Eligible);
        assert_eq!(eligible.outcome().as_str(), "eligible");
        assert_eq!(eligible.outcome().alert_result_code(), "eligible");
        assert_eq!(eligible.retry_class(), PolicyRetryClass::Applied);
        assert_eq!(eligible.latency(), Duration::from_millis(12));
        assert_signal_has_no_sensitive_material(&format!("{eligible:?}"));

        let unavailable = PolicySyncSignal::from_result(
            &Ok(PolicyState::unavailable()),
            PolicyRetryClass::None,
            Duration::ZERO,
        );
        assert_eq!(unavailable.outcome(), PolicySyncOutcome::PolicyUnavailable);
        assert_eq!(
            unavailable.outcome().alert_result_code(),
            "synchronization_failure"
        );

        let port_down = PolicySyncSignal::from_result(
            &Err(PolicyError::Unavailable),
            PolicyRetryClass::ProvisionRetry,
            Duration::from_secs(1),
        );
        assert_eq!(
            port_down.outcome(),
            PolicySyncOutcome::SynchronizationFailure
        );
        assert_eq!(
            port_down.outcome().alert_result_code(),
            "synchronization_failure"
        );
        assert_eq!(port_down.retry_class().as_str(), "provision_retry");

        assert_eq!(
            PolicySyncOutcome::from_result(&Err(PolicyError::InvalidRequest)).as_str(),
            "invalid_request"
        );
        assert_eq!(
            PolicySyncOutcome::from_result(&Err(PolicyError::Conflict)).alert_result_code(),
            "operation_conflict"
        );
        let unknown = rich_state("internal_grant_id");
        assert_eq!(
            PolicySyncOutcome::from_result(&Ok(unknown)),
            PolicySyncOutcome::SynchronizationFailure
        );
        assert_signal_has_no_sensitive_material(&format!(
            "{:?}",
            PolicySyncSignal::from_result(
                &Ok(rich_state("consent_required")),
                PolicyRetryClass::ExactReplay,
                Duration::from_micros(4),
            )
        ));
    }

    fn entry(purpose: &str, approved: bool) -> RegistryEntry<'_> {
        RegistryEntry {
            purpose,
            approved,
            applicability: "all",
        }
    }

    #[test]
    fn registry_with_approved_terms_and_privacy_is_valid() {
        let status =
            DocumentRegistryStatus::from_current(&[entry("privacy", true), entry("terms", true)]);
        assert!(status.is_valid());
        assert!(status.missing_approved().is_empty());
    }

    #[test]
    fn invalid_registry_names_each_missing_approved_document() {
        let empty = DocumentRegistryStatus::from_current(&[]);
        assert!(!empty.is_valid());
        assert_eq!(empty.missing_approved(), REQUIRED_DOCUMENT_PURPOSES);

        let draft_terms =
            DocumentRegistryStatus::from_current(&[entry("terms", false), entry("privacy", true)]);
        assert!(!draft_terms.is_valid());
        assert_eq!(draft_terms.missing_approved(), ["terms"]);

        let only_terms = DocumentRegistryStatus::from_current(&[entry("terms", true)]);
        assert!(!only_terms.is_valid());
        assert_eq!(only_terms.missing_approved(), ["privacy"]);

        let narrowed = DocumentRegistryStatus::from_current(&[
            entry("terms", true),
            RegistryEntry {
                purpose: "privacy",
                approved: true,
                applicability: "adults",
            },
        ]);
        assert!(!narrowed.is_valid());
        assert_eq!(narrowed.missing_approved(), ["privacy"]);

        let extra = DocumentRegistryStatus::from_current(&[
            entry("terms", true),
            entry("privacy", true),
            entry("cookies", true),
        ]);
        assert!(!extra.is_valid());
        assert!(extra.missing_approved().is_empty());
    }

    #[tokio::test]
    async fn runtime_debug_redacts_the_telemetry_sink() {
        let runtime =
            AccountPolicyRuntime::new(lazy_pool(), SECRET.to_vec(), Arc::new(ClosedProvisioner))
                .expect("runtime")
                .with_telemetry(Arc::new(NoopPolicyTelemetry));
        let rendered = format!("{runtime:?}");
        assert!(rendered.contains("PolicyTelemetrySink(REDACTED)"));
        assert!(!rendered.contains("5a5a5a"));
        assert!(!rendered.contains(&hex::encode(SECRET)));
    }
}
