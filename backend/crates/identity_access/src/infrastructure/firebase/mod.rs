//! Firebase verification adapter internals.

use std::sync::Arc;

use shared_kernel::ServerClock;

use crate::application::ports::ExternalTokenVerifier;
use crate::interface::firebase_verifier::{
    CertificateCachePolicy, CertificateHttpSource, CertificateRefreshJitter,
    FirebaseSigningKeyReadiness, FirebaseVerifierBuildError, FirebaseVerifierHandle,
    FirebaseVerifierSettings,
};

mod certificate_cache;
mod jwt_verifier;

use certificate_cache::{
    FirebaseCertificateCache, ReqwestCertificateHttpSource, SystemCertificateRefreshJitter,
};
use jwt_verifier::FirebaseJwtVerifier;

#[cfg(feature = "firebase-test-support")]
pub(crate) use certificate_cache::CertificateRedirectPolicyEvidence;

#[cfg(feature = "firebase-test-support")]
pub(crate) fn production_certificate_transport_evidence_for_test()
-> certificate_cache::CertificateTransportEvidenceSnapshot {
    certificate_cache::production_certificate_transport_evidence()
}

pub(crate) fn build_production_verifier(
    settings: FirebaseVerifierSettings,
    clock: Arc<dyn ServerClock + Send + Sync>,
    policy: CertificateCachePolicy,
) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
    let source = Arc::new(ReqwestCertificateHttpSource::new(policy)?);
    build_verifier(
        settings,
        source,
        clock,
        Arc::new(SystemCertificateRefreshJitter),
        policy,
    )
}

pub(crate) fn build_verifier(
    settings: FirebaseVerifierSettings,
    certificate_source: Arc<dyn CertificateHttpSource>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    jitter: Arc<dyn CertificateRefreshJitter>,
    policy: CertificateCachePolicy,
) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
    let cache = Arc::new(FirebaseCertificateCache::new(
        certificate_source,
        Arc::clone(&clock),
        jitter,
        policy,
    ));
    let verifier: Arc<dyn ExternalTokenVerifier> = Arc::new(FirebaseJwtVerifier::new(
        settings.project_id(),
        settings.issuer(),
        Arc::clone(&cache) as _,
        clock,
    )?);
    Ok(Arc::new(FirebaseVerifierHandle::new(
        verifier,
        cache as Arc<dyn FirebaseSigningKeyReadiness>,
    )))
}
