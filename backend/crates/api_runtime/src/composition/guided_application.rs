//! Guided runtime composition (T141).
//!
//! Wires validated settings, schema-scoped pools, Firebase bearer auth, identity
//! access/consent resolution, profile and guided ScreenDocument routes, the active
//! catalogue, static Vue assets, liveness, guided-MVP readiness (feature seed
//! `language-profile-onboarding-enabled` plus catalogue), input bounds, GCRA rate
//! limits, trusted-proxy abuse scope, and graceful drain.
//!
//! Does not start experiment delivery, event ingestion, workers, retention, or
//! full observability. The `guided_server` binary (`cargo run -p api_runtime
//! --bin guided_server`) is the process entrypoint for this composition.

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use account_policy::application::document_origin::{
    DOCUMENT_ORIGIN_CONTEXT_ENV, DocumentOriginInputs, document_origin_binding,
};
use account_policy::interface::{AccountPolicyRuntime, DocumentMode, DocumentRegistryCheck};
use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use identity_access::application::ResolveProductUser;
use identity_access::application::ports::{
    AdultEligibilityDecision, ExternalIdentity, ExternalTokenVerifier, IdentityAuditCorrelationId,
    PolicyLifecycle, ProductAccessDecision, ProvisionPolicyPrincipalCommand,
    ProvisionPolicyPrincipalError, RequiredConsentDecision, VerifiedExternalPrincipal,
};
use identity_access::interface::exact_bearer_test_verifier::ExactBearerTestVerifier;
use identity_access::interface::firebase_verifier::{
    FirebaseSigningKeyReadiness, FirebaseVerifierSettings, build_firebase_verifier,
};
use identity_access::interface::identity_runtime::{IdentityRuntime, IdentityRuntimeError};
use language_profile::application::ReadCatalogue;
use language_profile::interface::catalogue_runtime::CatalogueRuntime;
use language_profile::interface::profile_runtime::{ProfileRuntime, ProfileRuntimeError};
use onboarding::application::ports::TimingAnchorIssuer;
use onboarding::interface::onboarding_runtime::{OnboardingRuntime, OnboardingRuntimeError};
use onboarding::interface::timing_anchor::timing_anchor_issuer_from_secret;
use rand::TryRng;
use rand::rngs::SysRng;
use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;
use tokio::net::TcpListener;

use super::resolve_onboarding_screen::ResolveOnboardingScreen;
use super::vocabulary::VocabularyComposition;
use crate::config::{
    EnvSettingsSource, KeyMaterialLoadError, PoolBuildError, RuntimeSettings, SchemaScopedPoolSet,
    SettingsError, SettingsSource, load_hmac_secret_bytes,
};
use crate::http::auth_middleware::{ExternalAuthState, require_external_auth};
use crate::http::error_envelope::{
    CorrelationIdProvider, RequestCorrelationId, api_error_response,
};
use crate::http::error_map::resolve_product_user_error_response;
use crate::http::preview_gate::PreviewGate;
use crate::http::router::{
    GuidedRouteControls, router_shell_with_static_assets, with_guided_route_controls,
    with_vocabulary_not_found, with_vocabulary_routes,
};
use crate::http::routes::vocabulary::observe_vocabulary_requests;
use crate::http::routes::{
    LanguageProfileRouteState, OnboardingScreenRouteState, register_language_profile_routes,
    register_onboarding_screen_routes,
};
use crate::http::static_assets::{StaticAssetError, StaticAssetService};
use crate::http::{
    DecodeLimits, GuidedRateLimitState, ReadinessHandle, ReadinessState, TrustedProxyState,
    health_routes_with_guided_mvp,
};

/// Private listener used when `LEWO_HTTP_BIND_ADDR` is unset.
pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";
const BIND_ADDR_KEY: &str = "LEWO_HTTP_BIND_ADDR";
const AUTH_COMPOSITION_KEY: &str = "LEWO_GUIDED_AUTH_COMPOSITION";
const TEST_BEARER_KEY: &str = "LEWO_GUIDED_TEST_BEARER";
const TEST_ISSUER_KEY: &str = "LEWO_GUIDED_TEST_ISSUER";
const TEST_SUBJECT_KEY: &str = "LEWO_GUIDED_TEST_SUBJECT";
const TEST_AUTH_COMPOSITION: &str = "test";
const SYNTHETIC_POLICY_SOURCE_VERSION: &str = "synthetic-source-v1";
const SYNTHETIC_POLICY_VERSION: &str = "synthetic-policy-e2e-v1";
const SYNTHETIC_POLICY_DECIDED_SKEW_MICROS: i64 = 1_000_000;
const SYNTHETIC_POLICY_VALIDITY_MICROS: i64 = 365 * 24 * 60 * 60 * 1_000_000;

/// Fail-closed guided composition errors. Messages never include secrets.
#[derive(Debug, Error)]
pub enum GuidedApplicationError {
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Pools(#[from] PoolBuildError),
    #[error(transparent)]
    StaticAssets(#[from] StaticAssetError),
    #[error("guided bind address is invalid")]
    InvalidBindAddress,
    #[error("required key material is unreadable")]
    KeyMaterialUnreadable,
    #[error("required key material is invalid")]
    KeyMaterialInvalid,
    #[error("identity runtime configuration is invalid")]
    IdentityInvalid,
    #[error("identity runtime dependency is unavailable")]
    IdentityUnavailable,
    #[error("profile runtime configuration is invalid")]
    ProfileInvalid,
    #[error("onboarding runtime configuration is invalid")]
    OnboardingInvalid,
    #[error("firebase verifier configuration is invalid")]
    FirebaseInvalid,
    #[error("document origin binding is invalid")]
    DocumentOriginInvalid,
    #[error("firebase project is not a valid host label for the content security policy")]
    ContentSecurityPolicyProjectInvalid,
    #[error("guided test auth composition is invalid")]
    TestAuthInvalid,
    #[error("vocabulary configuration is invalid")]
    VocabularyInvalid,
    #[error(
        "the Firebase project is lewo-prod and the closed preview is off, but the document \
         registry is not valid; missing approved documents: {missing}. Publish the approved \
         documents or turn the closed preview on with LEWO_PREVIEW_LOGIN and \
         LEWO_PREVIEW_PASSWORD_SHA256"
    )]
    DocumentsMissing { missing: String },
    #[error(
        "the Firebase project is lewo-prod and the closed preview is off, but the document \
         registry could not be read; it needs approved documents, or the closed preview on \
         with LEWO_PREVIEW_LOGIN and LEWO_PREVIEW_PASSWORD_SHA256"
    )]
    DocumentRegistryUnavailable,
    #[error("failed to bind the guided HTTP listener")]
    Bind,
    #[error("guided HTTP server failed")]
    Serve,
}

/// Assembled guided HTTP process.
pub struct GuidedApplication {
    router: Router,
    readiness: ReadinessHandle,
    pools: SchemaScopedPoolSet,
    identity: IdentityRuntime,
    bind: SocketAddr,
    synthetic_policy_command: Option<ProvisionPolicyPrincipalCommand>,
    vocabulary: Option<VocabularyComposition>,
    document_registry_check: Option<Arc<dyn DocumentRegistryCheck>>,
}

impl fmt::Debug for GuidedApplication {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GuidedApplication")
            .field("bind", &self.bind)
            .field("pools", &self.pools)
            .field("identity", &"IdentityRuntime(REDACTED)")
            .finish_non_exhaustive()
    }
}

impl GuidedApplication {
    /// Load settings, construct pools and module facades, and assemble the router.
    ///
    /// Does not bind a socket, migrate, import the catalogue, or contact Firebase
    /// certificate endpoints. Tombstone key coverage is validated by [`Self::prepare`].
    pub fn from_source(source: &dyn SettingsSource) -> Result<Self, GuidedApplicationError> {
        let parts = build_guided_process_parts(source)?;
        let api = assemble_guided_api_routes(&parts);
        let protected = layer_protected_api(api, &parts, with_guided_route_controls);
        let health = health_routes_with_guided_mvp(
            parts.readiness.clone(),
            parts.catalogue.clone(),
            parts.onboarding.feature_configuration(),
            parts.settings.catalogue.activation_required,
        );
        let router = router_shell_with_static_assets(parts.assets.clone())
            .merge(health)
            .merge(protected)
            .merge(assemble_policy_api_routes(&parts));
        let router = with_vocabulary_not_found(router, Arc::clone(&parts.correlation_ids)).layer(
            middleware::from_fn_with_state(Arc::clone(&parts.correlation_ids), attach_correlation),
        );
        let router = with_preview_gate(router, &parts);
        Ok(Self {
            router,
            readiness: parts.readiness,
            pools: parts.pools,
            identity: parts.identity,
            bind: parts.bind,
            synthetic_policy_command: parts.synthetic_policy_command,
            vocabulary: parts.vocabulary,
            document_registry_check: parts.document_registry_check,
        })
    }

    /// Fail-closed deleted-identity key coverage required before serving identity routes.
    ///
    /// Explicit guided test composition also provisions the synthetic allowed+satisfied
    /// policy principal through [`IdentityRuntime::provision_policy_principal`].
    /// On `lewo-prod` with the closed preview off, first requires a valid
    /// document registry (033 FR-007).
    pub async fn prepare(&self) -> Result<(), GuidedApplicationError> {
        check_document_registry(self.document_registry_check.as_deref()).await?;
        self.identity
            .validate_tombstone_coverage()
            .await
            .map_err(|error| match error {
                IdentityRuntimeError::InvalidConfiguration => {
                    GuidedApplicationError::IdentityInvalid
                }
                IdentityRuntimeError::Unavailable => GuidedApplicationError::IdentityUnavailable,
            })?;
        if let Some(command) = self.synthetic_policy_command.clone() {
            self.identity
                .provision_policy_principal(command)
                .await
                .map_err(map_synthetic_policy_provision_error)?;
        }
        Ok(())
    }

    /// Bound HTTP listener used by this process.
    #[must_use]
    pub const fn bind_addr(&self) -> SocketAddr {
        self.bind
    }

    /// Shared readiness handle (tests and graceful shutdown).
    #[must_use]
    pub fn readiness(&self) -> ReadinessHandle {
        self.readiness.clone()
    }

    /// Router assembled for this process (tests).
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    #[cfg(test)]
    fn schedules_synthetic_policy_provision(&self) -> bool {
        self.synthetic_policy_command.is_some()
    }

    /// Serve until SIGINT/SIGTERM, mark `/ready` not-ready, drain, and close pools.
    pub async fn serve(self) -> Result<(), GuidedApplicationError> {
        let listener = TcpListener::bind(self.bind)
            .await
            .map_err(|_| GuidedApplicationError::Bind)?;
        let readiness = self.readiness.clone();
        let result = axum::serve(
            listener,
            self.router
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal(readiness))
        .await;
        self.pools.identity_access.pool().close().await;
        self.pools.language_profile.pool().close().await;
        self.pools.onboarding.pool().close().await;
        self.pools.account_policy.pool().close().await;
        if let Some(vocabulary) = &self.vocabulary {
            vocabulary.close().await;
        }
        result.map_err(|_| GuidedApplicationError::Serve)
    }
}

/// Load process environment settings and run the guided HTTP process.
pub async fn run() -> Result<(), GuidedApplicationError> {
    run_from_source(&EnvSettingsSource).await
}

/// Load settings from `source` and run the guided HTTP process.
pub async fn run_from_source(source: &dyn SettingsSource) -> Result<(), GuidedApplicationError> {
    let application = GuidedApplication::from_source(source)?;
    application.prepare().await?;
    application.serve().await
}

/// Shared process parts reused by full composition without duplicating route wiring.
pub(crate) struct GuidedProcessParts {
    pub(crate) account_policy: AccountPolicyRuntime,
    pub(crate) settings: RuntimeSettings,
    pub(crate) bind: SocketAddr,
    pub(crate) pools: SchemaScopedPoolSet,
    pub(crate) clock: Arc<dyn ServerClock + Send + Sync>,
    pub(crate) identity: IdentityRuntime,
    pub(crate) profile: ProfileRuntime,
    pub(crate) onboarding: OnboardingRuntime,
    pub(crate) catalogue: CatalogueRuntime,
    pub(crate) timing_anchors: Arc<dyn TimingAnchorIssuer>,
    pub(crate) correlation_ids: Arc<dyn CorrelationIdProvider>,
    pub(crate) auth: ExternalAuthState,
    pub(crate) firebase_signing_keys: Arc<dyn FirebaseSigningKeyReadiness>,
    pub(crate) assets: StaticAssetService,
    pub(crate) readiness: ReadinessHandle,
    pub(crate) synthetic_policy_command: Option<ProvisionPolicyPrincipalCommand>,
    /// Present only when `LEWO_VOCABULARY_ENABLED` is on (research R9).
    pub(crate) vocabulary: Option<VocabularyComposition>,
    /// Present only while the closed preview is on (033 FR-001).
    pub(crate) preview_gate: Option<PreviewGate>,
    /// Present only on `lewo-prod` with the closed preview off (033 FR-007).
    pub(crate) document_registry_check: Option<Arc<dyn DocumentRegistryCheck>>,
}

pub(crate) fn build_guided_process_parts(
    source: &dyn SettingsSource,
) -> Result<GuidedProcessParts, GuidedApplicationError> {
    let settings = RuntimeSettings::load(source)?;
    let bind = bind_addr(source)?;
    let deleted_identity_secret =
        load_hmac_secret(&settings.key_material.deleted_identity_hmac_path)?;
    let operation_digest_secret =
        load_hmac_secret(&settings.key_material.operation_digest_hmac_path)?;
    let timing_anchor_secret = load_hmac_secret(&settings.key_material.timing_anchor_hmac_path)?;
    let pools = SchemaScopedPoolSet::from_settings(&settings)?;
    let clock: Arc<dyn ServerClock + Send + Sync> = Arc::new(WallClock);
    let identity = IdentityRuntime::new(
        pools.identity_access.pool().clone(),
        deleted_identity_secret,
        Arc::clone(&clock),
        settings.retention.deleted_identity_non_rebinding,
    )
    .map_err(|_| GuidedApplicationError::IdentityInvalid)?;
    let profile = ProfileRuntime::new(
        pools.language_profile.pool().clone(),
        operation_digest_secret.clone(),
        Arc::clone(&clock),
    )
    .map_err(|error| match error {
        ProfileRuntimeError::InvalidConfiguration => GuidedApplicationError::ProfileInvalid,
    })?;
    let onboarding =
        OnboardingRuntime::new(pools.onboarding.pool().clone()).map_err(|error| match error {
            OnboardingRuntimeError::InvalidConfiguration => {
                GuidedApplicationError::OnboardingInvalid
            }
        })?;
    let timing_anchors = timing_anchor_issuer_from_secret(timing_anchor_secret, Arc::clone(&clock))
        .map_err(|_| GuidedApplicationError::OnboardingInvalid)?;
    let catalogue = CatalogueRuntime::new(pools.language_profile.pool().clone());
    let correlation_ids: Arc<dyn CorrelationIdProvider> = Arc::new(UuidCorrelationProvider);
    let auth_composition = guided_auth_composition(source)?;
    if matches!(auth_composition, GuidedAuthComposition::Test { .. }) && !bind.ip().is_loopback() {
        return Err(GuidedApplicationError::TestAuthInvalid);
    }
    let firebase_settings = FirebaseVerifierSettings::new(
        settings.firebase_trust.project_id.clone(),
        settings.firebase_trust.issuer_url.as_str().to_owned(),
        settings.firebase_trust.certificates_url.as_str().to_owned(),
    )
    .map_err(|_| GuidedApplicationError::FirebaseInvalid)?;
    let origin_context = source.get(DOCUMENT_ORIGIN_CONTEXT_ENV);
    // Isolated binding requires this variable to be absent. Empty and
    // whitespace-only values are present, so they must not be collapsed to None
    // the way the production verifier treats a blank composition.
    let raw_guided_auth = source.get(AUTH_COMPOSITION_KEY);
    let document_origin = document_origin_binding(DocumentOriginInputs {
        context: origin_context.as_deref(),
        project_id: Some(settings.firebase_trust.project_id.as_str()),
        issuer: Some(settings.firebase_trust.issuer_url.as_str()),
        guided_auth_composition: raw_guided_auth.as_deref(),
    })
    .map_err(|_| GuidedApplicationError::DocumentOriginInvalid)?;
    let firebase = build_firebase_verifier(firebase_settings, Arc::clone(&clock))
        .map_err(|_| GuidedApplicationError::FirebaseInvalid)?;
    let firebase_signing_keys: Arc<dyn FirebaseSigningKeyReadiness> =
        firebase.clone() as Arc<dyn FirebaseSigningKeyReadiness>;
    let (verifier, synthetic_policy_command): (
        Arc<dyn ExternalTokenVerifier>,
        Option<ProvisionPolicyPrincipalCommand>,
    ) = match auth_composition {
        GuidedAuthComposition::Production => (firebase.as_external_verifier(), None),
        GuidedAuthComposition::Test {
            bearer,
            issuer,
            subject,
        } => {
            let test_verifier =
                ExactBearerTestVerifier::new(bearer, issuer, subject, Arc::clone(&clock))
                    .map_err(|_| GuidedApplicationError::TestAuthInvalid)?;
            let command = synthetic_allowed_satisfied_command(
                test_verifier.external_identity().clone(),
                clock.now(),
            );
            (Arc::new(test_verifier), Some(command))
        }
    };
    let auth = ExternalAuthState::new(verifier, Arc::clone(&correlation_ids));
    // One setting closes the site and drops the documents, so neither happens
    // without the other (033 FR-006).
    let preview_gate = settings.preview.as_ref().map(|preview| {
        PreviewGate::new(
            preview,
            &operation_digest_secret,
            TrustedProxyState::from_settings(&settings.trusted_proxy),
            Arc::clone(&clock),
        )
    });
    let document_mode = if preview_gate.is_some() {
        DocumentMode::NotRequired
    } else {
        DocumentMode::Required
    };
    let account_policy = AccountPolicyRuntime::with_document_mode(
        pools.account_policy.pool().clone(),
        operation_digest_secret,
        Arc::new(identity.clone()),
        document_origin,
        document_mode,
    )
    .map_err(|_| GuidedApplicationError::IdentityInvalid)?;
    let document_registry_check: Option<Arc<dyn DocumentRegistryCheck>> =
        requires_document_registry(&settings.firebase_trust.project_id, preview_gate.is_some())
            .then(|| Arc::new(account_policy.clone()) as Arc<dyn DocumentRegistryCheck>);
    let content_security_policy =
        static_content_security_policy(&settings.firebase_trust.project_id)?;
    let assets = StaticAssetService::new(
        settings.static_assets.root.clone(),
        &content_security_policy,
    )?;
    let readiness = ReadinessHandle::new(ReadinessState::Ready);
    let vocabulary = VocabularyComposition::from_settings(
        &settings,
        profile.read_language_profile(),
        profile.read_language_set_version(),
        Arc::clone(&correlation_ids),
    )
    .map_err(|_| GuidedApplicationError::VocabularyInvalid)?;
    Ok(GuidedProcessParts {
        account_policy,
        settings,
        bind,
        pools,
        clock,
        identity,
        profile,
        onboarding,
        catalogue,
        timing_anchors,
        correlation_ids,
        auth,
        firebase_signing_keys,
        assets,
        readiness,
        synthetic_policy_command,
        vocabulary,
        preview_gate,
        document_registry_check,
    })
}

/// Firebase project whose open site needs approved documents (033 FR-007).
const PRODUCTION_FIREBASE_PROJECT: &str = "lewo-prod";

/// Only `lewo-prod` with the closed preview off needs a valid registry to start;
/// other projects keep starting with an empty one (033 FR-007).
fn requires_document_registry(project_id: &str, preview_on: bool) -> bool {
    project_id == PRODUCTION_FIREBASE_PROJECT && !preview_on
}

/// Ask `check`, when present, once whether the document registry is valid; an
/// invalid or unreadable registry stops the start (033 FR-007, AC-US3-001).
pub(crate) async fn check_document_registry(
    check: Option<&dyn DocumentRegistryCheck>,
) -> Result<(), GuidedApplicationError> {
    let Some(check) = check else {
        return Ok(());
    };
    let status = check
        .document_registry()
        .await
        .map_err(|_| GuidedApplicationError::DocumentRegistryUnavailable)?;
    if status.is_valid() {
        return Ok(());
    }
    let missing = if status.missing_approved().is_empty() {
        "none, but the registry holds documents other than terms and privacy".to_owned()
    } else {
        status.missing_approved().join(", ")
    };
    Err(GuidedApplicationError::DocumentsMissing { missing })
}

/// The closed-preview layer of 033 FR-002 around the whole `router` while the
/// preview is on; otherwise `router` unchanged.
pub(crate) fn with_preview_gate(router: Router, parts: &GuidedProcessParts) -> Router {
    match &parts.preview_gate {
        Some(gate) => gate.wrap(router, Arc::clone(&parts.correlation_ids)),
        None => router,
    }
}

/// `Content-Security-Policy` of every static file (FR-007); `project_id` names the
/// Firebase sign-in frame `https://<project>.firebaseapp.com`.
fn static_content_security_policy(project_id: &str) -> Result<String, GuidedApplicationError> {
    if !is_host_label(project_id) {
        return Err(GuidedApplicationError::ContentSecurityPolicyProjectInvalid);
    }
    Ok(format!(
        "default-src 'self'; style-src 'self'; img-src 'self'; form-action 'self'; \
         script-src 'self' https://apis.google.com; \
         connect-src 'self' https://identitytoolkit.googleapis.com https://securetoken.googleapis.com; \
         frame-src https://{project_id}.firebaseapp.com; \
         object-src 'none'; base-uri 'none'; frame-ancestors 'none'"
    ))
}

/// One DNS label: 1–63 lowercase letters, digits or hyphens, no hyphen at either end.
fn is_host_label(label: &str) -> bool {
    (1..=63).contains(&label.len())
        && !label.starts_with('-')
        && !label.ends_with('-')
        && label
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

pub(crate) fn assemble_guided_api_routes(parts: &GuidedProcessParts) -> Router {
    let resolve_product_user = parts.identity.resolve_product_user();
    let read_catalogue = ReadCatalogue::new(parts.catalogue.repository());
    let resolve_onboarding_screen = ResolveOnboardingScreen::new(
        parts.onboarding.feature_configuration(),
        parts.onboarding.experiment_configuration(),
        parts.onboarding.create_or_resume_screen_resolution(),
        parts.onboarding.finalize_screen_resolution(),
        parts.onboarding.record_compatibility_failure(),
        parts.onboarding.assign_experiment(),
        Arc::clone(&parts.timing_anchors),
        parts.onboarding.audit_policy(),
        parts.profile.read_language_profile(),
        read_catalogue,
        parts.profile.authorize_profile_operation(),
    );
    let profile_routes = register_language_profile_routes(
        Router::new(),
        LanguageProfileRouteState::new(
            resolve_product_user.clone(),
            parts.profile.read_language_profile(),
            parts.profile.mutate_language_profile(),
            Arc::clone(&parts.correlation_ids),
        ),
    );
    let routes = register_onboarding_screen_routes(
        profile_routes,
        OnboardingScreenRouteState::new(
            resolve_product_user,
            resolve_onboarding_screen,
            Arc::clone(&parts.correlation_ids),
        ),
    );
    // Vocabulary routes join the authenticated, policy-checked, rate-limited stack.
    with_vocabulary_routes(
        routes,
        parts
            .vocabulary
            .as_ref()
            .map(|vocabulary| vocabulary.routes.clone()),
    )
}

pub(crate) fn layer_protected_api(
    api: Router,
    parts: &GuidedProcessParts,
    with_controls: fn(Router, GuidedRouteControls) -> Router,
) -> Router {
    let identity_state = IdentityResolutionState {
        resolve_product_user: parts.identity.resolve_product_user(),
        correlation_ids: Arc::clone(&parts.correlation_ids),
    };
    let controls = GuidedRouteControls {
        trusted_proxy: TrustedProxyState::from_settings(&parts.settings.trusted_proxy),
        rate_limits: GuidedRateLimitState::from_settings(&parts.settings.rate_limits),
        decode_limits: DecodeLimits::approved(),
    };
    // Request order on protected product routes: bearer auth → policy refresh
    // (fail closed; skipped only for explicit loopback test composition) →
    // identity/consent resolution (inserts ProductUserId) → trusted proxy →
    // GCRA → JSON decode limits. Vocabulary request observation wraps the whole
    // stack so requests rejected by any of these layers are counted and logged.
    let api = with_controls(api, controls).layer(middleware::from_fn_with_state(
        identity_state,
        resolve_authenticated_identity,
    ));
    // Explicit existing synthetic test composition retains its non-production fixture.
    let api = if parts.synthetic_policy_command.is_none() {
        api.layer(middleware::from_fn_with_state(
            parts.account_policy.clone(),
            crate::http::routes::account_policy::require_policy,
        ))
    } else {
        api
    };
    api.layer(middleware::from_fn_with_state(
        parts.auth.clone(),
        require_external_auth,
    ))
    .layer(middleware::from_fn(observe_vocabulary_requests))
}

pub(crate) fn assemble_policy_api_routes(parts: &GuidedProcessParts) -> Router {
    // Policy routes authenticate a verified principal and never resolve ProductUser.
    // Outermost error surface rewrites auth/rate-limit envelopes to TypeSpec `{code}`
    // and forces Cache-Control: no-store, including early middleware failures.
    crate::http::routes::account_policy::routes(parts.account_policy.clone())
        .layer(middleware::from_fn_with_state(
            crate::http::rate_limit::PolicyRateLimitState::default(),
            crate::http::rate_limit::enforce_policy_principal_limits,
        ))
        .layer(middleware::from_fn_with_state(
            parts.auth.clone(),
            require_external_auth,
        ))
        .layer(middleware::from_fn_with_state(
            GuidedRateLimitState::from_settings(&parts.settings.rate_limits),
            crate::http::rate_limit::enforce_guided_rate_limits,
        ))
        .layer(middleware::from_fn_with_state(
            TrustedProxyState::from_settings(&parts.settings.trusted_proxy),
            crate::http::trusted_proxy::attach_abuse_scope,
        ))
        .layer(middleware::from_fn(
            crate::http::routes::account_policy::policy_error_surface,
        ))
}

#[derive(Clone)]
struct IdentityResolutionState {
    resolve_product_user: ResolveProductUser,
    correlation_ids: Arc<dyn CorrelationIdProvider>,
}

async fn resolve_authenticated_identity(
    State(state): State<IdentityResolutionState>,
    mut request: Request,
    next: Next,
) -> Response {
    let correlation_id = request
        .extensions()
        .get::<RequestCorrelationId>()
        .cloned()
        .unwrap_or_else(|| state.correlation_ids.next_correlation_id());
    let Some(principal) = request
        .extensions()
        .get::<VerifiedExternalPrincipal>()
        .cloned()
    else {
        return api_error_response(
            StatusCode::UNAUTHORIZED,
            "authentication_required",
            "error.authentication_required",
            &correlation_id,
        );
    };
    match state
        .resolve_product_user
        .resolve(
            principal.external_identity(),
            identity_audit_correlation(&correlation_id),
        )
        .await
    {
        Ok(resolved) => {
            request
                .extensions_mut()
                .insert(resolved.product_user().id());
            next.run(request).await
        }
        Err(error) => resolve_product_user_error_response(error, &correlation_id),
    }
}

pub(crate) async fn attach_correlation(
    State(provider): State<Arc<dyn CorrelationIdProvider>>,
    mut request: Request,
    next: Next,
) -> Response {
    if request.extensions().get::<RequestCorrelationId>().is_none() {
        request
            .extensions_mut()
            .insert(provider.next_correlation_id());
    }
    next.run(request).await
}

fn identity_audit_correlation(
    correlation_id: &RequestCorrelationId,
) -> Option<IdentityAuditCorrelationId> {
    parse_uuid_bytes(correlation_id.as_str()).map(IdentityAuditCorrelationId)
}

fn parse_uuid_bytes(value: &str) -> Option<[u8; 16]> {
    let bytes = value.as_bytes();
    if bytes.len() != 36
        || bytes[8] != b'-'
        || bytes[13] != b'-'
        || bytes[18] != b'-'
        || bytes[23] != b'-'
    {
        return None;
    }
    let mut decoded = [0_u8; 16];
    let mut high = None;
    let mut output = 0_usize;
    for (index, byte) in bytes.iter().copied().enumerate() {
        if matches!(index, 8 | 13 | 18 | 23) {
            continue;
        }
        let nibble = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => return None,
        };
        if let Some(first) = high.take() {
            decoded[output] = (first << 4) | nibble;
            output += 1;
        } else {
            high = Some(nibble);
        }
    }
    if output != decoded.len() || high.is_some() {
        return None;
    }
    Some(decoded)
}

fn bind_addr(source: &dyn SettingsSource) -> Result<SocketAddr, GuidedApplicationError> {
    match source.get(BIND_ADDR_KEY) {
        Some(raw) if !raw.trim().is_empty() => raw
            .trim()
            .parse()
            .map_err(|_| GuidedApplicationError::InvalidBindAddress),
        _ => DEFAULT_BIND_ADDR
            .parse()
            .map_err(|_| GuidedApplicationError::InvalidBindAddress),
    }
}

#[derive(Debug)]
enum GuidedAuthComposition {
    Production,
    Test {
        bearer: String,
        issuer: String,
        subject: String,
    },
}

fn guided_auth_composition(
    source: &dyn SettingsSource,
) -> Result<GuidedAuthComposition, GuidedApplicationError> {
    match source
        .get(AUTH_COMPOSITION_KEY)
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        None => Ok(GuidedAuthComposition::Production),
        Some(TEST_AUTH_COMPOSITION) => Ok(GuidedAuthComposition::Test {
            bearer: required_test_auth_value(source, TEST_BEARER_KEY)?,
            issuer: required_test_auth_value(source, TEST_ISSUER_KEY)?,
            subject: required_test_auth_value(source, TEST_SUBJECT_KEY)?,
        }),
        Some(_) => Err(GuidedApplicationError::TestAuthInvalid),
    }
}

fn required_test_auth_value(
    source: &dyn SettingsSource,
    key: &str,
) -> Result<String, GuidedApplicationError> {
    source
        .get(key)
        .map(|raw| raw.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or(GuidedApplicationError::TestAuthInvalid)
}

fn synthetic_allowed_satisfied_command(
    external_identity: ExternalIdentity,
    now: ServerInstant,
) -> ProvisionPolicyPrincipalCommand {
    ProvisionPolicyPrincipalCommand {
        external_identity,
        source_version: SYNTHETIC_POLICY_SOURCE_VERSION.to_owned(),
        lifecycle: PolicyLifecycle::Active,
        product_access: ProductAccessDecision::Allowed,
        required_consent: RequiredConsentDecision::Satisfied,
        adult_eligibility: AdultEligibilityDecision::Unknown,
        adult_evidence: None,
        policy_version: SYNTHETIC_POLICY_VERSION.to_owned(),
        decided_at: ServerInstant::from_unix_micros(
            now.as_unix_micros()
                .saturating_sub(SYNTHETIC_POLICY_DECIDED_SKEW_MICROS),
        ),
        valid_until: ServerInstant::from_unix_micros(
            now.as_unix_micros()
                .saturating_add(SYNTHETIC_POLICY_VALIDITY_MICROS),
        ),
    }
}

fn map_synthetic_policy_provision_error(
    error: ProvisionPolicyPrincipalError,
) -> GuidedApplicationError {
    match error {
        ProvisionPolicyPrincipalError::RepositoryUnavailable
        | ProvisionPolicyPrincipalError::PersistenceConflict
        | ProvisionPolicyPrincipalError::StoredStateInvalid => {
            GuidedApplicationError::IdentityUnavailable
        }
        ProvisionPolicyPrincipalError::MissingData
        | ProvisionPolicyPrincipalError::StaleEvidence
        | ProvisionPolicyPrincipalError::AmbiguousEvidence
        | ProvisionPolicyPrincipalError::ConflictingEvidence => {
            GuidedApplicationError::TestAuthInvalid
        }
    }
}

pub(crate) fn load_hmac_secret(path: &Path) -> Result<Vec<u8>, GuidedApplicationError> {
    load_hmac_secret_bytes(path).map_err(|error| match error {
        KeyMaterialLoadError::Unreadable => GuidedApplicationError::KeyMaterialUnreadable,
        KeyMaterialLoadError::Invalid => GuidedApplicationError::KeyMaterialInvalid,
    })
}

async fn shutdown_signal(readiness: ReadinessHandle) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
    readiness
        .set(ReadinessState::not_ready_shutting_down())
        .await;
}

struct WallClock;

impl ServerClock for WallClock {
    fn now(&self) -> ServerInstant {
        let micros = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_micros()).ok())
            .unwrap_or(0);
        ServerInstant::from_unix_micros(micros)
    }
}

#[derive(Debug)]
struct UuidCorrelationProvider;

impl CorrelationIdProvider for UuidCorrelationProvider {
    fn next_correlation_id(&self) -> RequestCorrelationId {
        RequestCorrelationId::new(generate_uuid_v4_text())
            .expect("generated correlation is a valid UUID")
    }
}

fn generate_uuid_v4_text() -> String {
    let mut bytes = [0_u8; 16];
    SysRng
        .try_fill_bytes(&mut bytes)
        .expect("OS randomness unavailable");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        bytes[0],
        bytes[1],
        bytes[2],
        bytes[3],
        bytes[4],
        bytes[5],
        bytes[6],
        bytes[7],
        bytes[8],
        bytes[9],
        bytes[10],
        bytes[11],
        bytes[12],
        bytes[13],
        bytes[14],
        bytes[15]
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::settings::{MapSettingsSource, injected_map_settings_for_unit_tests};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir() -> std::path::PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time")
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("lewo-guided-t141-{nanos}-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("temp dir");
        dir
    }

    fn write_hmac(dir: &Path, name: &str) -> std::path::PathBuf {
        let path = dir.join(name);
        fs::write(&path, [0x5a_u8; 32]).expect("hmac");
        path
    }

    fn guided_settings_source() -> (MapSettingsSource, std::path::PathBuf) {
        let dir = unique_temp_dir();
        let deleted = write_hmac(&dir, "deleted-identity.hmac");
        let operation = write_hmac(&dir, "operation-digest.hmac");
        let timing = write_hmac(&dir, "timing-anchor.hmac");
        let assets = dir.join("dist");
        fs::create_dir_all(&assets).expect("assets");
        let source = injected_map_settings_for_unit_tests()
            .with(
                "LEWO_KEY_DELETED_IDENTITY_HMAC_PATH",
                deleted.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_KEY_OPERATION_DIGEST_HMAC_PATH",
                operation.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_KEY_TIMING_ANCHOR_HMAC_PATH",
                timing.to_string_lossy().into_owned(),
            )
            .with(
                "LEWO_STATIC_ASSETS_ROOT",
                assets.to_string_lossy().into_owned(),
            )
            .with(BIND_ADDR_KEY, "127.0.0.1:0");
        (source, dir)
    }

    #[test]
    fn bind_addr_defaults_to_private_listener() {
        let source = MapSettingsSource::new();
        let addr = bind_addr(&source).expect("default bind");
        assert_eq!(addr.to_string(), DEFAULT_BIND_ADDR);
    }

    #[test]
    fn bind_addr_rejects_invalid_value() {
        let source = MapSettingsSource::new().with(BIND_ADDR_KEY, "not-a-socket");
        assert!(matches!(
            bind_addr(&source),
            Err(GuidedApplicationError::InvalidBindAddress)
        ));
    }

    #[test]
    fn hmac_loader_rejects_wrong_size_without_echoing_bytes() {
        let dir = unique_temp_dir();
        let path = dir.join("short.hmac");
        fs::write(&path, b"too-short").expect("write");
        let error = load_hmac_secret(&path).expect_err("size");
        let display = error.to_string();
        assert!(matches!(error, GuidedApplicationError::KeyMaterialInvalid));
        assert!(!display.contains("too-short"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn correlation_provider_emits_uuid_v4() {
        let id = UuidCorrelationProvider.next_correlation_id();
        assert_eq!(id.as_str().len(), 36);
        assert_eq!(&id.as_str()[14..15], "4");
    }

    #[tokio::test]
    async fn from_source_assembles_guided_routes_without_workers_or_events() {
        let (source, dir) = guided_settings_source();
        let application = GuidedApplication::from_source(&source).expect("assemble");
        assert_eq!(application.bind_addr().to_string(), "127.0.0.1:0");
        assert!(application.readiness().get().await.is_ready());
        let _router = application.router();
        assert!(!application.schedules_synthetic_policy_provision());
        let source_text = include_str!("guided_application.rs");
        let workers_import = concat!("crate", "::", "workers", "::");
        let observability_import = concat!("crate", "::", "observability", "::");
        let events_module = concat!("onboarding", "_", "events");
        let experiment_worker = concat!("experiment", "_", "analysis", "_", "worker");
        assert!(
            !source_text.contains(workers_import),
            "guided composition must not start workers"
        );
        assert!(
            !source_text.contains(observability_import),
            "guided composition must not initialize full observability"
        );
        assert!(
            !source_text.contains(events_module),
            "guided composition must not register event ingestion"
        );
        assert!(
            !source_text.contains(experiment_worker),
            "guided composition must not wire experiment delivery"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    // `PREVIEW_HASH` is the SHA-256 of the password "test".
    const PREVIEW_HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    async fn get_text(router: Router, path: &str) -> (u16, String) {
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let mut request = axum::http::Request::builder()
            .uri(path)
            .body(axum::body::Body::empty())
            .expect("request");
        request
            .extensions_mut()
            .insert(axum::extract::ConnectInfo(SocketAddr::from((
                [127, 0, 0, 1],
                40000,
            ))));
        let response = router.oneshot(request).await.expect("oneshot");
        let status = response.status().as_u16();
        let body = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn without_preview_setting_router_and_policy_mode_do_not_change() {
        let (source, dir) = guided_settings_source();
        let parts = build_guided_process_parts(&source).expect("parts");
        assert!(parts.preview_gate.is_none());
        assert_eq!(parts.account_policy.document_mode(), DocumentMode::Required);
        let router = GuidedApplication::from_source(&source)
            .expect("assemble")
            .router();
        let (status, body) = get_text(router.clone(), "/api/v1/language-profile").await;
        assert_eq!(status, 401, "{body}");
        assert!(body.contains("authentication_required"), "{body}");
        let (status, body) = get_text(router.clone(), "/").await;
        assert_ne!(status, 200, "{body}");
        assert!(!body.contains("/preview/sign-in"), "{body}");
        assert_eq!(get_text(router.clone(), "/preview/style.css").await.0, 404);
        assert_eq!(get_text(router, "/live").await.0, 200);
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn preview_setting_closes_whole_router_and_drops_documents() {
        let (source, dir) = guided_settings_source();
        let source = source
            .with("LEWO_PREVIEW_LOGIN", "preview-unit-login")
            .with("LEWO_PREVIEW_PASSWORD_SHA256", PREVIEW_HASH);
        let parts = build_guided_process_parts(&source).expect("parts");
        assert!(parts.preview_gate.is_some());
        assert_eq!(
            parts.account_policy.document_mode(),
            DocumentMode::NotRequired
        );
        let router = GuidedApplication::from_source(&source)
            .expect("assemble")
            .router();
        let (status, body) = get_text(router.clone(), "/").await;
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("action=\"/preview/sign-in\""), "{body}");
        for path in ["/api/v1/language-profile", "/api/v1/account-policy"] {
            let (status, body) = get_text(router.clone(), path).await;
            assert_eq!(status, 401, "{path}: {body}");
            assert!(
                body.contains("\"code\":\"preview_closed\""),
                "{path}: {body}"
            );
        }
        assert_eq!(get_text(router.clone(), "/assets/app.js").await.0, 404);
        assert_eq!(get_text(router.clone(), "/preview/style.css").await.0, 200);
        assert_eq!(get_text(router, "/live").await.0, 200);
        let _ = fs::remove_dir_all(&dir);
    }

    struct FakeRegistry {
        answer: Result<Vec<(&'static str, bool)>, account_policy::application::PolicyError>,
        asked: std::sync::atomic::AtomicUsize,
    }

    impl FakeRegistry {
        fn new(
            answer: Result<Vec<(&'static str, bool)>, account_policy::application::PolicyError>,
        ) -> Self {
            Self {
                answer,
                asked: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn asked(&self) -> usize {
            self.asked.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl DocumentRegistryCheck for FakeRegistry {
        async fn document_registry(
            &self,
        ) -> Result<
            account_policy::interface::DocumentRegistryStatus,
            account_policy::application::PolicyError,
        > {
            self.asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let documents = self.answer.clone()?;
            let entries: Vec<_> = documents
                .iter()
                .map(
                    |(purpose, approved)| account_policy::interface::RegistryEntry {
                        purpose,
                        approved: *approved,
                        applicability: "all",
                    },
                )
                .collect();
            Ok(account_policy::interface::DocumentRegistryStatus::from_current(&entries))
        }
    }

    #[tokio::test]
    async fn invalid_registry_stops_start_naming_missing_documents_and_settings() {
        let empty = FakeRegistry::new(Ok(vec![]));
        let error = check_document_registry(Some(&empty))
            .await
            .expect_err("empty registry");
        assert_eq!(empty.asked(), 1);
        let message = error.to_string();
        assert!(
            matches!(&error, GuidedApplicationError::DocumentsMissing { missing } if missing == "terms, privacy"),
            "{message}"
        );
        for needle in [
            "lewo-prod",
            "terms, privacy",
            "LEWO_PREVIEW_LOGIN",
            "LEWO_PREVIEW_PASSWORD_SHA256",
        ] {
            assert!(message.contains(needle), "{needle}: {message}");
        }

        let draft_privacy = FakeRegistry::new(Ok(vec![("terms", true), ("privacy", false)]));
        let message = check_document_registry(Some(&draft_privacy))
            .await
            .expect_err("draft privacy")
            .to_string();
        assert!(
            message.contains("missing approved documents: privacy."),
            "{message}"
        );

        let down = FakeRegistry::new(Err(account_policy::application::PolicyError::Unavailable));
        let error = check_document_registry(Some(&down))
            .await
            .expect_err("unreadable registry");
        assert!(matches!(
            error,
            GuidedApplicationError::DocumentRegistryUnavailable
        ));
        assert!(error.to_string().contains("LEWO_PREVIEW_PASSWORD_SHA256"));
    }

    #[tokio::test]
    async fn valid_registry_lets_start_continue_after_one_question() {
        let valid = FakeRegistry::new(Ok(vec![("terms", true), ("privacy", true)]));
        check_document_registry(Some(&valid))
            .await
            .expect("valid registry");
        assert_eq!(valid.asked(), 1);
        check_document_registry(None).await.expect("no check");
    }

    #[tokio::test]
    async fn registry_is_checked_only_on_lewo_prod_with_preview_off() {
        let (source, dir) = guided_settings_source();
        let other = build_guided_process_parts(&source).expect("other project");
        assert_ne!(other.settings.firebase_trust.project_id, "lewo-prod");
        assert!(other.document_registry_check.is_none());

        let prod = source.with("LEWO_FIREBASE_PROJECT_ID", "lewo-prod");
        let open = build_guided_process_parts(&prod).expect("lewo-prod");
        assert!(open.document_registry_check.is_some());

        let closed = prod
            .with("LEWO_PREVIEW_LOGIN", "preview-unit-login")
            .with("LEWO_PREVIEW_PASSWORD_SHA256", PREVIEW_HASH);
        let preview = build_guided_process_parts(&closed).expect("lewo-prod preview");
        assert!(preview.document_registry_check.is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn static_content_security_policy_matches_fr_007_table() {
        let policy = static_content_security_policy("lewo-test").expect("policy");
        let mut directives: Vec<&str> = policy.split("; ").collect();
        directives.sort_unstable();
        assert_eq!(
            directives,
            [
                "base-uri 'none'",
                "connect-src 'self' https://identitytoolkit.googleapis.com https://securetoken.googleapis.com",
                "default-src 'self'",
                "form-action 'self'",
                "frame-ancestors 'none'",
                "frame-src https://lewo-test.firebaseapp.com",
                "img-src 'self'",
                "object-src 'none'",
                "script-src 'self' https://apis.google.com",
                "style-src 'self'",
            ]
        );
        assert!(!policy.contains("unsafe-inline"));
        assert!(!policy.contains("unsafe-eval"));
    }

    #[test]
    fn static_content_security_policy_refuses_project_that_is_no_host_label() {
        let too_long = "a".repeat(64);
        for project in [
            "", "-lewo", "lewo-", "Lewo", "lewo.app", "lewo/x", &too_long,
        ] {
            assert!(
                matches!(
                    static_content_security_policy(project),
                    Err(GuidedApplicationError::ContentSecurityPolicyProjectInvalid)
                ),
                "{project:?} must be refused"
            );
        }
        assert!(static_content_security_policy(&"a".repeat(63)).is_ok());
    }

    #[tokio::test]
    async fn from_source_stops_when_project_is_no_host_label() {
        let (source, dir) = guided_settings_source();
        let source = source.with("LEWO_FIREBASE_PROJECT_ID", "a".repeat(64));
        assert!(matches!(
            GuidedApplication::from_source(&source),
            Err(GuidedApplicationError::ContentSecurityPolicyProjectInvalid)
        ));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_guided_source_keeps_production_firebase_verifier() {
        let source_text = include_str!("guided_application.rs");
        assert!(source_text.contains("build_firebase_verifier"));
        assert!(source_text.contains("ExactBearerTestVerifier"));
        assert!(source_text.contains("LEWO_GUIDED_AUTH_COMPOSITION"));
        assert!(source_text.contains("provision_policy_principal"));
        assert!(source_text.contains("ProvisionPolicyPrincipalCommand"));
    }

    #[test]
    fn guided_verifier_composition_is_production_by_default() {
        let source = MapSettingsSource::new();
        assert!(matches!(
            guided_auth_composition(&source),
            Ok(GuidedAuthComposition::Production)
        ));
    }

    #[test]
    fn guided_verifier_composition_requires_explicit_test_inputs() {
        let missing_bearer = MapSettingsSource::new()
            .with(AUTH_COMPOSITION_KEY, TEST_AUTH_COMPOSITION)
            .with(
                TEST_ISSUER_KEY,
                "https://securetoken.google.com/demo-project",
            )
            .with(TEST_SUBJECT_KEY, "e2e-onboarding-online");
        assert!(matches!(
            guided_auth_composition(&missing_bearer),
            Err(GuidedApplicationError::TestAuthInvalid)
        ));

        let unknown = MapSettingsSource::new().with(AUTH_COMPOSITION_KEY, "emulator");
        assert!(matches!(
            guided_auth_composition(&unknown),
            Err(GuidedApplicationError::TestAuthInvalid)
        ));

        let explicit = MapSettingsSource::new()
            .with(AUTH_COMPOSITION_KEY, TEST_AUTH_COMPOSITION)
            .with(TEST_BEARER_KEY, "fake-id-token")
            .with(
                TEST_ISSUER_KEY,
                "https://securetoken.google.com/demo-project",
            )
            .with(TEST_SUBJECT_KEY, "e2e-onboarding-online");
        match guided_auth_composition(&explicit) {
            Ok(GuidedAuthComposition::Test {
                bearer,
                issuer,
                subject,
            }) => {
                assert_eq!(bearer, "fake-id-token");
                assert_eq!(issuer, "https://securetoken.google.com/demo-project");
                assert_eq!(subject, "e2e-onboarding-online");
            }
            other => panic!("expected explicit test composition, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn isolated_document_origin_refuses_mismatched_startup_pair() {
        let (source, dir) = guided_settings_source();
        let mismatched = source
            .clone()
            .with(DOCUMENT_ORIGIN_CONTEXT_ENV, "lewo-test");
        let error = GuidedApplication::from_source(&mismatched).expect_err("mismatched pair");
        assert!(matches!(
            error,
            GuidedApplicationError::DocumentOriginInvalid
        ));
        assert!(!error.to_string().contains("test.lewo.app"));
        assert!(!error.to_string().contains("demo-project"));

        let guided = source
            .clone()
            .with(DOCUMENT_ORIGIN_CONTEXT_ENV, "lewo-test")
            .with("LEWO_FIREBASE_PROJECT_ID", "lewo-test")
            .with(AUTH_COMPOSITION_KEY, TEST_AUTH_COMPOSITION)
            .with(TEST_BEARER_KEY, "fake-id-token")
            .with(TEST_ISSUER_KEY, "https://securetoken.google.com/lewo-test")
            .with(TEST_SUBJECT_KEY, "synthetic-subject");
        let guided_error = GuidedApplication::from_source(&guided).expect_err("guided pair");
        assert!(matches!(
            guided_error,
            GuidedApplicationError::DocumentOriginInvalid
        ));

        let isolated = source
            .with(DOCUMENT_ORIGIN_CONTEXT_ENV, "lewo-test")
            .with("LEWO_FIREBASE_PROJECT_ID", "lewo-test");
        GuidedApplication::from_source(&isolated).expect("exact isolated pair assembles");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn isolated_document_origin_refuses_blank_guided_auth() {
        let (source, dir) = guided_settings_source();
        let isolated = source
            .clone()
            .with(DOCUMENT_ORIGIN_CONTEXT_ENV, "lewo-test")
            .with("LEWO_FIREBASE_PROJECT_ID", "lewo-test");
        for raw in ["", " ", "\t", " \t "] {
            let present = isolated.clone().with(AUTH_COMPOSITION_KEY, raw);
            let error = GuidedApplication::from_source(&present)
                .expect_err("present blank guided auth is not unset");
            assert!(matches!(
                error,
                GuidedApplicationError::DocumentOriginInvalid
            ));
            let display = error.to_string();
            assert!(!display.contains("test.lewo.app"));
            assert!(!display.contains("LEWO_GUIDED_AUTH_COMPOSITION"));
            assert!(!display.contains("fake-id-token"));
        }

        for raw in ["", " "] {
            let production = source.clone().with(AUTH_COMPOSITION_KEY, raw);
            let application = GuidedApplication::from_source(&production)
                .expect("blank guided auth stays production when the context is unset");
            assert!(!application.schedules_synthetic_policy_provision());
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn project_id_lewo_test_without_context_still_assembles() {
        let (source, dir) = guided_settings_source();
        let source = source.with("LEWO_FIREBASE_PROJECT_ID", "lewo-test");
        GuidedApplication::from_source(&source).expect("production origin stays active");
        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn explicit_test_composition_schedules_policy_port_provision() {
        let (source, dir) = guided_settings_source();
        let source = source
            .with(AUTH_COMPOSITION_KEY, TEST_AUTH_COMPOSITION)
            .with(TEST_BEARER_KEY, "fake-id-token")
            .with(
                TEST_ISSUER_KEY,
                "https://securetoken.google.com/demo-project",
            )
            .with(TEST_SUBJECT_KEY, "e2e-onboarding-online");
        let application = GuidedApplication::from_source(&source).expect("assemble");
        assert!(application.schedules_synthetic_policy_provision());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_display_does_not_embed_hmac_bytes() {
        let display = GuidedApplicationError::KeyMaterialInvalid.to_string();
        assert!(!display.contains("5a"));
        assert!(!display.contains("hmac"));
        assert!(
            !GuidedApplicationError::TestAuthInvalid
                .to_string()
                .contains("fake-id-token")
        );
    }

    #[test]
    fn policy_routes_skip_product_user_and_refresh_before_identity() {
        let source = include_str!("guided_application.rs");
        let layer_fn = source
            .split("pub(crate) fn layer_protected_api")
            .nth(1)
            .expect("layer_protected_api")
            .split("pub(crate) fn assemble_policy_api_routes")
            .next()
            .expect("layer body");
        let require_policy = layer_fn
            .find("require_policy")
            .expect("product requests refresh policy");
        let identity = layer_fn
            .find("resolve_authenticated_identity")
            .expect("identity resolution");
        assert!(
            require_policy > identity,
            "require_policy is layered after identity so Axum runs it first"
        );

        let assemble = source
            .split("fn assemble_policy_api_routes")
            .nth(1)
            .expect("assemble_policy_api_routes")
            .split("struct IdentityResolutionState")
            .next()
            .expect("assemble body");
        assert!(assemble.contains("require_external_auth"));
        assert!(assemble.contains("enforce_policy_principal_limits"));
        assert!(assemble.contains("policy_error_surface"));
        assert!(!assemble.contains("resolve_authenticated_identity"));
        assert!(!assemble.contains("resolve_product_user"));
    }
}
