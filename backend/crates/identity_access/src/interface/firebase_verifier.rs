//! Module-owned construction boundary for the Firebase verifier.
//!
//! Firebase-specific construction inputs remain here. Consumers receive an
//! [`ExternalTokenVerifier`] and never import private infrastructure modules.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use shared_kernel::ServerClock;
use thiserror::Error;

use crate::application::ports::{
    ExternalTokenVerificationError, ExternalTokenVerifier, SecretBearerToken,
    VerifiedExternalPrincipal,
};

/// The only Firebase signing-certificate trust origin approved by ADR-0004.
pub const FIREBASE_CERTIFICATES_URL: &str =
    "https://www.googleapis.com/robot/v1/metadata/x509/securetoken@system.gserviceaccount.com";

/// Fixed certificate-fetch and freshness bounds from ADR-0004.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CertificateCachePolicy {
    response_body_max_bytes: usize,
    certificate_entry_max_count: usize,
    key_id_max_bytes: usize,
    pem_max_bytes: usize,
    minimum_usable_ttl: Duration,
    maximum_usable_ttl: Duration,
    connect_timeout: Duration,
    request_timeout: Duration,
}

impl CertificateCachePolicy {
    #[must_use]
    pub(crate) const fn firebase_default() -> Self {
        Self {
            response_body_max_bytes: 256 * 1024,
            certificate_entry_max_count: 16,
            key_id_max_bytes: 128,
            pem_max_bytes: 16 * 1024,
            minimum_usable_ttl: Duration::from_secs(60),
            maximum_usable_ttl: Duration::from_secs(24 * 60 * 60),
            connect_timeout: Duration::from_secs(2),
            request_timeout: Duration::from_secs(5),
        }
    }

    #[must_use]
    pub(crate) const fn response_body_max_bytes(self) -> usize {
        self.response_body_max_bytes
    }

    #[must_use]
    pub(crate) const fn certificate_entry_max_count(self) -> usize {
        self.certificate_entry_max_count
    }

    #[must_use]
    pub(crate) const fn key_id_max_bytes(self) -> usize {
        self.key_id_max_bytes
    }

    #[must_use]
    pub(crate) const fn pem_max_bytes(self) -> usize {
        self.pem_max_bytes
    }

    #[must_use]
    pub(crate) const fn minimum_usable_ttl(self) -> Duration {
        self.minimum_usable_ttl
    }

    #[must_use]
    pub(crate) const fn maximum_usable_ttl(self) -> Duration {
        self.maximum_usable_ttl
    }

    #[must_use]
    pub(crate) const fn connect_timeout(self) -> Duration {
        self.connect_timeout
    }

    #[must_use]
    pub(crate) const fn request_timeout(self) -> Duration {
        self.request_timeout
    }
}

impl Default for CertificateCachePolicy {
    fn default() -> Self {
        Self::firebase_default()
    }
}

/// Validated Firebase verification configuration.
#[derive(Clone, PartialEq, Eq)]
pub struct FirebaseVerifierSettings {
    project_id: Box<str>,
    issuer: Box<str>,
}

impl FirebaseVerifierSettings {
    pub fn new(
        project_id: String,
        issuer: String,
        certificates_url: String,
    ) -> Result<Self, FirebaseVerifierBuildError> {
        if project_id.is_empty()
            || project_id.len() > 128
            || project_id
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte.is_ascii_whitespace())
        {
            return Err(FirebaseVerifierBuildError::InvalidSettings);
        }
        let expected_issuer = format!("https://securetoken.google.com/{project_id}");
        if issuer != expected_issuer || issuer.chars().count() > 512 {
            return Err(FirebaseVerifierBuildError::InvalidSettings);
        }
        // Exact byte equality intentionally rejects URL-equivalent spellings, explicit
        // ports, userinfo, query/fragment data, and alternate hosts or paths.
        if certificates_url != FIREBASE_CERTIFICATES_URL {
            return Err(FirebaseVerifierBuildError::InvalidSettings);
        }
        Ok(Self {
            project_id: project_id.into_boxed_str(),
            issuer: issuer.into_boxed_str(),
        })
    }

    pub(crate) fn project_id(&self) -> &str {
        &self.project_id
    }

    pub(crate) fn issuer(&self) -> &str {
        &self.issuer
    }
}

impl fmt::Debug for FirebaseVerifierSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseVerifierSettings")
            .field("project_id", &"REDACTED")
            .field("issuer", &"REDACTED")
            .finish()
    }
}

/// Bounded certificate transport failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum CertificateHttpSourceError {
    #[error("certificate transport timed out")]
    Timeout,
    #[error("certificate transport failed")]
    Transport,
    #[error("certificate response exceeded its size bound")]
    ResponseTooLarge,
    #[error("certificate response metadata was invalid")]
    InvalidResponse,
}

/// Bounded response returned by an injected certificate transport.
pub(crate) struct CertificateHttpResponse {
    status: u16,
    cache_control: Option<String>,
    age: Option<String>,
    body: Vec<u8>,
}

impl CertificateHttpResponse {
    #[must_use]
    pub(crate) fn new(
        status: u16,
        cache_control: Option<String>,
        age: Option<String>,
        body: Vec<u8>,
    ) -> Self {
        Self {
            status,
            cache_control,
            age,
            body,
        }
    }

    pub(crate) const fn status(&self) -> u16 {
        self.status
    }

    pub(crate) fn cache_control(&self) -> Option<&str> {
        self.cache_control.as_deref()
    }

    pub(crate) fn age(&self) -> Option<&str> {
        self.age.as_deref()
    }

    pub(crate) fn body(&self) -> &[u8] {
        &self.body
    }
}

impl fmt::Debug for CertificateHttpResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CertificateHttpResponse")
            .field("status", &self.status)
            .field("cache_control", &self.cache_control.is_some())
            .field("age", &self.age.is_some())
            .field("body_bytes", &self.body.len())
            .finish()
    }
}

/// Fetches the one configured Firebase certificate document.
#[async_trait]
pub(crate) trait CertificateHttpSource: Send + Sync + fmt::Debug {
    async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError>;
}

/// Supplies a signed jitter offset in basis points.
///
/// The cache clamps the result to `-1000..=1000` (±10%).
pub(crate) trait CertificateRefreshJitter: Send + Sync + fmt::Debug {
    fn jitter_basis_points(&self) -> i16;
}

/// Safe construction failures; configuration values and URLs are never included.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FirebaseVerifierBuildError {
    #[error("Firebase verifier settings are invalid")]
    InvalidSettings,
    #[error("Firebase certificate transport could not be constructed")]
    TransportConstruction,
}

/// Bounded Firebase signing-certificate readiness (T275). Never includes key material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirebaseSigningKeyHealth {
    Ready,
    Unavailable,
}

/// Module-owned probe for a usable cached Firebase signing-certificate set.
#[async_trait]
pub trait FirebaseSigningKeyReadiness: Send + Sync {
    async fn signing_key_health(&self) -> FirebaseSigningKeyHealth;
}

/// Public module-owned verifier handle.
pub struct FirebaseVerifierHandle {
    inner: Arc<dyn ExternalTokenVerifier>,
    signing_keys: Arc<dyn FirebaseSigningKeyReadiness>,
}

impl FirebaseVerifierHandle {
    pub(crate) fn new(
        inner: Arc<dyn ExternalTokenVerifier>,
        signing_keys: Arc<dyn FirebaseSigningKeyReadiness>,
    ) -> Self {
        Self {
            inner,
            signing_keys,
        }
    }

    /// Clone as the provider-neutral application port used by API middleware.
    #[must_use]
    pub fn as_external_verifier(self: &Arc<Self>) -> Arc<dyn ExternalTokenVerifier> {
        self.clone()
    }

    /// Fail-closed probe: a non-empty, unexpired signing-certificate set is usable.
    pub async fn signing_key_health(&self) -> FirebaseSigningKeyHealth {
        self.signing_keys.signing_key_health().await
    }
}

impl fmt::Debug for FirebaseVerifierHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseVerifierHandle")
            .field("inner", &self.inner)
            .field("signing_keys", &"FirebaseSigningKeyReadiness(REDACTED)")
            .finish()
    }
}

#[async_trait]
impl FirebaseSigningKeyReadiness for FirebaseVerifierHandle {
    async fn signing_key_health(&self) -> FirebaseSigningKeyHealth {
        self.signing_keys.signing_key_health().await
    }
}

#[async_trait]
impl ExternalTokenVerifier for FirebaseVerifierHandle {
    async fn verify(
        &self,
        token: &SecretBearerToken,
    ) -> Result<VerifiedExternalPrincipal, ExternalTokenVerificationError> {
        self.inner.verify(token).await
    }
}

/// Construct the production rustls-only certificate transport and verifier.
pub fn build_firebase_verifier(
    settings: FirebaseVerifierSettings,
    clock: Arc<dyn ServerClock + Send + Sync>,
) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
    crate::infrastructure::firebase::build_production_verifier(
        settings,
        clock,
        CertificateCachePolicy::firebase_default(),
    )
}

/// Deterministic certificate injection for the `lewo_tests` package only.
///
/// This module does not exist for default-feature production consumers.
#[cfg(feature = "firebase-test-support")]
pub mod test_support {
    use super::*;

    /// Bounded synthetic certificate transport failures.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
    pub enum CertificateHttpSourceError {
        #[error("certificate transport timed out")]
        Timeout,
        #[error("certificate transport failed")]
        Transport,
        #[error("certificate response exceeded its size bound")]
        ResponseTooLarge,
        #[error("certificate response metadata was invalid")]
        InvalidResponse,
    }

    /// Bounded synthetic response used without contacting the real endpoint.
    pub struct CertificateHttpResponse {
        status: u16,
        cache_control: Option<String>,
        age: Option<String>,
        body: Vec<u8>,
    }

    impl CertificateHttpResponse {
        #[must_use]
        pub fn new(
            status: u16,
            cache_control: Option<String>,
            age: Option<String>,
            body: Vec<u8>,
        ) -> Self {
            Self {
                status,
                cache_control,
                age,
                body,
            }
        }
    }

    impl fmt::Debug for CertificateHttpResponse {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.debug_struct("CertificateHttpResponse")
                .field("status", &self.status)
                .field("cache_control", &self.cache_control.is_some())
                .field("age", &self.age.is_some())
                .field("body_bytes", &self.body.len())
                .finish()
        }
    }

    /// Synthetic certificate source available only through this non-default feature.
    #[async_trait]
    pub trait CertificateHttpSource: Send + Sync + fmt::Debug {
        async fn fetch(&self) -> Result<CertificateHttpResponse, CertificateHttpSourceError>;
    }

    /// Deterministic refresh jitter available only through this non-default feature.
    pub trait CertificateRefreshJitter: Send + Sync + fmt::Debug {
        fn jitter_basis_points(&self) -> i16;
    }

    /// Fixed bounded refresh jitter.
    #[derive(Debug, Clone, Copy)]
    pub struct FixedCertificateRefreshJitter {
        basis_points: i16,
    }

    impl FixedCertificateRefreshJitter {
        pub fn new(basis_points: i16) -> Result<Self, FirebaseVerifierBuildError> {
            if !(-1_000..=1_000).contains(&basis_points) {
                return Err(FirebaseVerifierBuildError::InvalidSettings);
            }
            Ok(Self { basis_points })
        }
    }

    impl CertificateRefreshJitter for FixedCertificateRefreshJitter {
        fn jitter_basis_points(&self) -> i16 {
            self.basis_points
        }
    }

    /// Parser bounds used to prove that the injected policy is authoritative.
    #[derive(Debug, Clone, Copy)]
    pub struct TestCertificateCachePolicy {
        certificate_entry_max_count: usize,
        key_id_max_bytes: usize,
        pem_max_bytes: usize,
    }

    impl TestCertificateCachePolicy {
        pub fn new(
            certificate_entry_max_count: usize,
            key_id_max_bytes: usize,
            pem_max_bytes: usize,
        ) -> Result<Self, FirebaseVerifierBuildError> {
            if certificate_entry_max_count == 0 || key_id_max_bytes == 0 || pem_max_bytes == 0 {
                return Err(FirebaseVerifierBuildError::InvalidSettings);
            }
            Ok(Self {
                certificate_entry_max_count,
                key_id_max_bytes,
                pem_max_bytes,
            })
        }

        fn into_internal(self) -> super::CertificateCachePolicy {
            let mut policy = super::CertificateCachePolicy::firebase_default();
            policy.certificate_entry_max_count = self.certificate_entry_max_count;
            policy.key_id_max_bytes = self.key_id_max_bytes;
            policy.pem_max_bytes = self.pem_max_bytes;
            policy
        }
    }

    struct SourceAdapter(Arc<dyn CertificateHttpSource>);

    impl fmt::Debug for SourceAdapter {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("SourceAdapter(REDACTED)")
        }
    }

    #[async_trait]
    impl super::CertificateHttpSource for SourceAdapter {
        async fn fetch(
            &self,
        ) -> Result<super::CertificateHttpResponse, super::CertificateHttpSourceError> {
            self.0
                .fetch()
                .await
                .map(|response| {
                    super::CertificateHttpResponse::new(
                        response.status,
                        response.cache_control,
                        response.age,
                        response.body,
                    )
                })
                .map_err(|error| match error {
                    CertificateHttpSourceError::Timeout => {
                        super::CertificateHttpSourceError::Timeout
                    }
                    CertificateHttpSourceError::Transport => {
                        super::CertificateHttpSourceError::Transport
                    }
                    CertificateHttpSourceError::ResponseTooLarge => {
                        super::CertificateHttpSourceError::ResponseTooLarge
                    }
                    CertificateHttpSourceError::InvalidResponse => {
                        super::CertificateHttpSourceError::InvalidResponse
                    }
                })
        }
    }

    struct JitterAdapter(Arc<dyn CertificateRefreshJitter>);

    impl fmt::Debug for JitterAdapter {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("JitterAdapter")
        }
    }

    impl super::CertificateRefreshJitter for JitterAdapter {
        fn jitter_basis_points(&self) -> i16 {
            self.0.jitter_basis_points()
        }
    }

    /// Construct a verifier with deterministic injected dependencies.
    pub fn build_firebase_verifier_with_dependencies(
        settings: FirebaseVerifierSettings,
        certificate_source: Arc<dyn CertificateHttpSource>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        jitter: Arc<dyn CertificateRefreshJitter>,
    ) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
        crate::infrastructure::firebase::build_verifier(
            settings,
            Arc::new(SourceAdapter(certificate_source)),
            clock,
            Arc::new(JitterAdapter(jitter)),
            super::CertificateCachePolicy::firebase_default(),
        )
    }

    /// Production certificate redirect policy evidence.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum ProductionCertificateRedirectPolicy {
        Disabled,
    }

    /// Production certificate transport policy evidence (redirects, timeouts, HTTPS, endpoint).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct ProductionCertificateTransportEvidence {
        redirect_policy: ProductionCertificateRedirectPolicy,
        https_only: bool,
        connect_timeout: Duration,
        request_timeout: Duration,
        approved_endpoint: String,
    }

    impl ProductionCertificateTransportEvidence {
        #[must_use]
        pub fn redirect_policy(&self) -> ProductionCertificateRedirectPolicy {
            self.redirect_policy
        }

        #[must_use]
        pub fn https_only(&self) -> bool {
            self.https_only
        }

        #[must_use]
        pub fn connect_timeout(&self) -> Duration {
            self.connect_timeout
        }

        #[must_use]
        pub fn request_timeout(&self) -> Duration {
            self.request_timeout
        }

        #[must_use]
        pub fn approved_endpoint(&self) -> &str {
            &self.approved_endpoint
        }
    }

    /// Return the exact production certificate transport settings used by reqwest.
    #[must_use]
    pub fn production_certificate_transport_evidence() -> ProductionCertificateTransportEvidence {
        let evidence =
            crate::infrastructure::firebase::production_certificate_transport_evidence_for_test();
        let redirect_policy = match evidence.redirect_policy {
            crate::infrastructure::firebase::CertificateRedirectPolicyEvidence::Disabled => {
                ProductionCertificateRedirectPolicy::Disabled
            }
        };
        ProductionCertificateTransportEvidence {
            redirect_policy,
            https_only: evidence.https_only,
            connect_timeout: evidence.connect_timeout,
            request_timeout: evidence.request_timeout,
            approved_endpoint: evidence.approved_endpoint,
        }
    }

    /// Construct a verifier with deterministic dependencies and parser bounds.
    pub fn build_firebase_verifier_with_policy(
        settings: FirebaseVerifierSettings,
        certificate_source: Arc<dyn CertificateHttpSource>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        jitter: Arc<dyn CertificateRefreshJitter>,
        policy: TestCertificateCachePolicy,
    ) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
        crate::infrastructure::firebase::build_verifier(
            settings,
            Arc::new(SourceAdapter(certificate_source)),
            clock,
            Arc::new(JitterAdapter(jitter)),
            policy.into_internal(),
        )
    }
}
