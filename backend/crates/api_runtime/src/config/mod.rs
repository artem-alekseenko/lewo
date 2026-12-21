//! Runtime configuration namespace.

pub mod database;
pub mod settings;

pub use database::{
    AccountPolicyPool, IdentityAccessPool, KnowledgePool, LanguageProfilePool, LearningPool,
    OnboardingPool, OwnedSchema, PoolBuildError, PoolConnectivityError, SchemaScopedPoolSet,
    VocabularyPoolSet,
};
pub use settings::{
    DEFAULT_AUTH_EVENTS_PER_MINUTE, DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
    DEFAULT_AUTH_READS_PER_MINUTE, DEFAULT_EVENT_ENVELOPE_MAX_BYTES, DEFAULT_JWT_MAX_BYTES,
    DEFAULT_MAX_TARGET_LANGUAGES, DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
    DEFAULT_PROFILE_MUTATION_MAX_BYTES, DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, EnvSettingsSource,
    HMAC_SECRET_MAX_BYTES, HMAC_SECRET_MIN_BYTES, KeyMaterialLoadError, MapSettingsSource,
    RateLimitSettings, RuntimeSettings, SettingsError, SettingsSource, VocabularySettings,
    load_hmac_secret_bytes,
};
