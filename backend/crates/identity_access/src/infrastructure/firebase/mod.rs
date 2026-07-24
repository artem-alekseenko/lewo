//! Firebase verification adapter internals.

use std::sync::Arc;

use shared_kernel::ServerClock;

use crate::application::ports::ExternalTokenVerifier;
use crate::interface::firebase_verifier::{
    CertificateCachePolicy, CertificateHttpSource, CertificateRefreshJitter,
    FIREBASE_CERTIFICATES_URL, FirebaseVerifierBuildError, FirebaseVerifierHandle,
    FirebaseVerifierSettings,
};

mod certificate_cache;
mod jwt_verifier;

use certificate_cache::{
    FirebaseCertificateCache, ReqwestCertificateHttpSource, SystemCertificateRefreshJitter,
};
use jwt_verifier::FirebaseJwtVerifier;

pub(crate) fn build_production_verifier(
    settings: FirebaseVerifierSettings,
    clock: Arc<dyn ServerClock + Send + Sync>,
    policy: CertificateCachePolicy,
) -> Result<Arc<FirebaseVerifierHandle>, FirebaseVerifierBuildError> {
    let source = Arc::new(ReqwestCertificateHttpSource::new(
        FIREBASE_CERTIFICATES_URL,
        policy,
    )?);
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
        cache,
        clock,
    )?);
    Ok(Arc::new(FirebaseVerifierHandle::new(verifier)))
}
