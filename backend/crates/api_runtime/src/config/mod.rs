//! Runtime configuration namespace.

pub mod database;
pub mod settings;

pub use database::{
    IdentityAccessPool, LanguageProfilePool, OnboardingPool, OwnedSchema, PoolBuildError,
    SchemaScopedPoolSet,
};
pub use settings::{
    DEFAULT_AUTH_EVENTS_PER_MINUTE, DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
    DEFAULT_AUTH_READS_PER_MINUTE, DEFAULT_EVENT_ENVELOPE_MAX_BYTES, DEFAULT_JWT_MAX_BYTES,
    DEFAULT_MAX_TARGET_LANGUAGES, DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
    DEFAULT_PROFILE_MUTATION_MAX_BYTES, DEFAULT_SCREEN_DOCUMENT_MAX_BYTES, EnvSettingsSource,
    MapSettingsSource, RateLimitSettings, RuntimeSettings, SettingsError, SettingsSource,
};
