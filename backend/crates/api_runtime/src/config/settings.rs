//! Structured immutable runtime settings (T041).
//!
//! Loads from a deterministic [`SettingsSource`]. Approved CL-001 / CL-002 / FR-SEC-002
//! numeric defaults are encoded here as the single runtime source of truth. Secrets and
//! trust material are represented as paths or connection references only — contents are
//! never loaded in this module.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Duration;

use identity_access::interface::firebase_verifier::FIREBASE_CERTIFICATES_URL;
use thiserror::Error;
use url::Url;

/// Reads configuration keys without requiring global process environment mutation.
pub trait SettingsSource {
    fn get(&self, key: &str) -> Option<String>;
}

/// Production source backed by process environment variables.
#[derive(Debug, Default, Clone, Copy)]
pub struct EnvSettingsSource;

impl SettingsSource for EnvSettingsSource {
    fn get(&self, key: &str) -> Option<String> {
        std::env::var(key).ok()
    }
}

/// In-memory source for deterministic tests and injected configuration.
///
/// Debug output never prints keys or values (credentials, paths, URLs, or
/// arbitrary caller-supplied settings).
#[derive(Clone, Default)]
pub struct MapSettingsSource {
    values: BTreeMap<String, String>,
}

impl fmt::Debug for MapSettingsSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MapSettingsSource")
            .field("entry_count", &self.values.len())
            .field("values", &"REDACTED")
            .finish()
    }
}

impl MapSettingsSource {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.values.insert(key.into(), value.into());
        self
    }

    pub fn insert(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.values.insert(key.into(), value.into());
    }
}

impl SettingsSource for MapSettingsSource {
    fn get(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }
}

/// Fail-closed settings load / validation errors.
///
/// Messages may name a setting key but never echo credentials, key material, tokens,
/// certificates, or other raw secrets.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SettingsError {
    #[error("missing required setting: {0}")]
    Missing(&'static str),
    #[error("invalid setting {setting}: {reason}")]
    Invalid {
        setting: &'static str,
        reason: &'static str,
    },
}

/// Approved HTTP / payload bounds (FR-SEC-002, CL-001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpLimits {
    pub jwt_max_bytes: u32,
    pub profile_mutation_max_bytes: u32,
    pub screen_document_max_bytes: u32,
    pub event_envelope_max_bytes: u32,
    pub max_target_languages: u32,
}

/// Retention and deletion horizons (CL-001 / CL-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetentionSettings {
    pub log_retention: Duration,
    pub trace_retention: Duration,
    pub onboarding_analytics_retention: Duration,
    pub security_audit_retention: Duration,
    pub active_store_deletion_deadline: Duration,
    pub backup_deletion_deadline: Duration,
    pub deleted_identity_non_rebinding: Duration,
    pub previous_contract_major_support: Duration,
    pub screen_document_cache_lifetime: Duration,
    pub operation_validity_lifetime: Duration,
}

/// Exposure retry bound (CL-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExposureRetrySettings {
    pub max_attempts: u32,
    pub window: Duration,
}

/// Authenticated and pre-authentication rate limits (CL-002).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitSettings {
    pub authenticated_reads_per_minute: u32,
    pub authenticated_mutations_per_minute: u32,
    pub authenticated_events_per_minute: u32,
    pub pre_authenticated_requests_per_minute: u32,
}

/// Firebase project trust configuration (paths / endpoints only).
#[derive(Clone, PartialEq, Eq)]
pub struct FirebaseTrustSettings {
    pub project_id: String,
    pub issuer_url: Url,
    pub certificates_url: Url,
}

impl fmt::Debug for FirebaseTrustSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FirebaseTrustSettings")
            .field("project_id", &self.project_id)
            .field("issuer_url", &self.issuer_url.as_str())
            .field("certificates_url", &self.certificates_url.as_str())
            .finish()
    }
}

/// Exact trusted reverse-proxy peer (socket peer match).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedProxySettings {
    pub peer: TrustedProxyPeer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustedProxyPeer {
    Ip(IpAddr),
    Socket(SocketAddr),
}

impl fmt::Display for TrustedProxyPeer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ip(ip) => write!(f, "{ip}"),
            Self::Socket(addr) => write!(f, "{addr}"),
        }
    }
}

/// HMAC secret length bounds shared by composition and readiness (T041/T275).
pub const HMAC_SECRET_MIN_BYTES: usize = 32;
pub const HMAC_SECRET_MAX_BYTES: usize = 64;

/// Fail-closed HMAC file load. Messages never include path or secret bytes.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum KeyMaterialLoadError {
    #[error("required key material is unreadable")]
    Unreadable,
    #[error("required key material is invalid")]
    Invalid,
}

/// Read one purpose-separated HMAC secret from an operator-supplied path.
pub fn load_hmac_secret_bytes(path: &Path) -> Result<Vec<u8>, KeyMaterialLoadError> {
    let bytes = std::fs::read(path).map_err(|_| KeyMaterialLoadError::Unreadable)?;
    if !(HMAC_SECRET_MIN_BYTES..=HMAC_SECRET_MAX_BYTES).contains(&bytes.len()) {
        return Err(KeyMaterialLoadError::Invalid);
    }
    Ok(bytes)
}

/// Purpose-separated key-material file paths. Contents are never loaded here.
#[derive(Clone, PartialEq, Eq)]
pub struct KeyMaterialSettings {
    pub deleted_identity_hmac_path: PathBuf,
    pub operation_digest_hmac_path: PathBuf,
    pub event_digest_hmac_path: PathBuf,
    pub timing_anchor_hmac_path: PathBuf,
}

impl KeyMaterialSettings {
    /// Paths that must exist for validated-config readiness (contents are not loaded here).
    #[must_use]
    pub fn hmac_paths(&self) -> [&Path; 4] {
        [
            self.deleted_identity_hmac_path.as_path(),
            self.operation_digest_hmac_path.as_path(),
            self.event_digest_hmac_path.as_path(),
            self.timing_anchor_hmac_path.as_path(),
        ]
    }
}

impl fmt::Debug for KeyMaterialSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyMaterialSettings")
            .field(
                "deleted_identity_hmac_path",
                &self.deleted_identity_hmac_path,
            )
            .field(
                "operation_digest_hmac_path",
                &self.operation_digest_hmac_path,
            )
            .field("event_digest_hmac_path", &self.event_digest_hmac_path)
            .field("timing_anchor_hmac_path", &self.timing_anchor_hmac_path)
            .finish()
    }
}

/// Language catalogue activation/readiness policy.
///
/// Runtime settings do not select the publication source. The production importer embeds
/// the reviewed catalogue at compile time (Phase 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueSettings {
    pub activation_required: bool,
}

/// Connection secret for SQLx. Debug output is always redacted.
///
/// Raw credential-bearing URLs are never exposed through public methods.
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseConnectionSecret {
    url: String,
    /// PostgreSQL runtime role username (private; never shown in Debug).
    role_username: String,
}

impl DatabaseConnectionSecret {
    /// Crate-private accessor for schema-scoped pool construction only.
    #[must_use]
    pub(crate) fn connection_url(&self) -> &str {
        &self.url
    }
}

impl fmt::Debug for DatabaseConnectionSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DatabaseConnectionSecret(REDACTED)")
    }
}

/// Schema-scoped database runtime settings.
#[derive(Clone, PartialEq, Eq)]
pub struct DatabaseSettings {
    pub account_policy: DatabaseConnectionSecret,
    pub identity_access: DatabaseConnectionSecret,
    pub language_profile: DatabaseConnectionSecret,
    pub onboarding: DatabaseConnectionSecret,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
    pub idle_timeout: Duration,
    pub connect_timeout: Duration,
}

impl fmt::Debug for DatabaseSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseSettings")
            .field("account_policy", &self.account_policy)
            .field("identity_access", &self.identity_access)
            .field("language_profile", &self.language_profile)
            .field("onboarding", &self.onboarding)
            .field("max_connections", &self.max_connections)
            .field("acquire_timeout", &self.acquire_timeout)
            .field("idle_timeout", &self.idle_timeout)
            .field("connect_timeout", &self.connect_timeout)
            .finish()
    }
}

/// Compiled Vue asset root (already built; never built by Rust).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaticAssetsSettings {
    pub root: PathBuf,
}

/// Immutable operational settings object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSettings {
    pub http_limits: HttpLimits,
    pub retention: RetentionSettings,
    pub exposure_retry: ExposureRetrySettings,
    pub rate_limits: RateLimitSettings,
    pub firebase_trust: FirebaseTrustSettings,
    pub trusted_proxy: TrustedProxySettings,
    pub key_material: KeyMaterialSettings,
    pub catalogue: CatalogueSettings,
    pub database: DatabaseSettings,
    pub static_assets: StaticAssetsSettings,
    /// `LEWO_VOCABULARY_ENABLED` (default `false`): vocabulary routes are mounted only
    /// when set (feature 018 research R9).
    pub vocabulary_enabled: bool,
    /// Vocabulary pools and sources; `Some` exactly when `vocabulary_enabled`.
    pub vocabulary: Option<VocabularySettings>,
    /// Closed preview (FR-001); `Some` exactly when both preview settings are set.
    pub preview: Option<PreviewSettings>,
}

/// Longest accepted `LEWO_PREVIEW_LOGIN`, in characters (FR-001).
pub const PREVIEW_LOGIN_MAX_CHARS: usize = 64;

/// Closed preview credentials (FR-001). Debug output never shows a value.
#[derive(Clone, PartialEq, Eq)]
pub struct PreviewSettings {
    login: String,
    password_sha256: [u8; 32],
}

impl PreviewSettings {
    /// `LEWO_PREVIEW_LOGIN`.
    #[must_use]
    pub fn login(&self) -> &str {
        &self.login
    }

    /// Decoded `LEWO_PREVIEW_PASSWORD_SHA256`.
    #[must_use]
    pub fn password_sha256(&self) -> &[u8; 32] {
        &self.password_sha256
    }
}

impl fmt::Debug for PreviewSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreviewSettings(REDACTED)")
    }
}

/// Runtime inputs of the vocabulary routes (feature 018), read only when the flag is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VocabularySettings {
    /// `LEWO_DATABASE_KNOWLEDGE_URL`: runtime `lewo_knowledge` role.
    pub knowledge_database: DatabaseConnectionSecret,
    /// `LEWO_DATABASE_LEARNING_URL`: runtime `lewo_learning` role.
    pub learning_database: DatabaseConnectionSecret,
    /// Raw `LEWO_KNOWLEDGE_SOURCES` value; unset selects the knowledge default list.
    pub knowledge_sources: Option<String>,
}

/// Approved FR-SEC-002 / CL-001 defaults.
pub const DEFAULT_JWT_MAX_BYTES: u32 = 16 * 1024;
pub const DEFAULT_PROFILE_MUTATION_MAX_BYTES: u32 = 64 * 1024;
pub const DEFAULT_SCREEN_DOCUMENT_MAX_BYTES: u32 = 256 * 1024;
pub const DEFAULT_EVENT_ENVELOPE_MAX_BYTES: u32 = 16 * 1024;
pub const DEFAULT_MAX_TARGET_LANGUAGES: u32 = 5;

pub const DEFAULT_LOG_RETENTION_DAYS: u64 = 60;
pub const DEFAULT_TRACE_RETENTION_DAYS: u64 = 14;
pub const DEFAULT_ONBOARDING_ANALYTICS_RETENTION_DAYS: u64 = 90;
pub const DEFAULT_SECURITY_AUDIT_RETENTION_DAYS: u64 = 365;
pub const DEFAULT_ACTIVE_STORE_DELETION_DAYS: u64 = 30;
pub const DEFAULT_BACKUP_DELETION_DAYS: u64 = 90;
pub const DEFAULT_DELETED_IDENTITY_NON_REBINDING_DAYS: u64 = 180;
pub const DEFAULT_PREVIOUS_CONTRACT_MAJOR_SUPPORT_DAYS: u64 = 180;
pub const DEFAULT_SCREEN_DOCUMENT_CACHE_HOURS: u64 = 24;
pub const DEFAULT_OPERATION_VALIDITY_DAYS: u64 = 7;

pub const DEFAULT_EXPOSURE_RETRY_ATTEMPTS: u32 = 10;
pub const DEFAULT_EXPOSURE_RETRY_WINDOW_DAYS: u64 = 7;

pub const DEFAULT_AUTH_READS_PER_MINUTE: u32 = 60;
pub const DEFAULT_AUTH_MUTATIONS_PER_MINUTE: u32 = 10;
pub const DEFAULT_AUTH_EVENTS_PER_MINUTE: u32 = 60;
pub const DEFAULT_PREAUTH_REQUESTS_PER_MINUTE: u32 = 120;

pub const DEFAULT_DB_MAX_CONNECTIONS: u32 = 5;
pub const DEFAULT_DB_ACQUIRE_TIMEOUT_SECS: u64 = 5;
pub const DEFAULT_DB_IDLE_TIMEOUT_SECS: u64 = 300;
pub const DEFAULT_DB_CONNECT_TIMEOUT_SECS: u64 = 5;

pub const DEFAULT_FIREBASE_CERTIFICATES_URL: &str = FIREBASE_CERTIFICATES_URL;

const KEY_JWT_MAX: &str = "LEWO_HTTP_JWT_MAX_BYTES";
const KEY_MUTATION_MAX: &str = "LEWO_HTTP_PROFILE_MUTATION_MAX_BYTES";
const KEY_SCREEN_MAX: &str = "LEWO_HTTP_SCREEN_DOCUMENT_MAX_BYTES";
const KEY_EVENT_MAX: &str = "LEWO_HTTP_EVENT_ENVELOPE_MAX_BYTES";
const KEY_MAX_TARGETS: &str = "LEWO_HTTP_MAX_TARGET_LANGUAGES";

const KEY_LOG_RETENTION: &str = "LEWO_RETENTION_LOG_DAYS";
const KEY_TRACE_RETENTION: &str = "LEWO_RETENTION_TRACE_DAYS";
const KEY_ONBOARDING_RETENTION: &str = "LEWO_RETENTION_ONBOARDING_ANALYTICS_DAYS";
const KEY_AUDIT_RETENTION: &str = "LEWO_RETENTION_SECURITY_AUDIT_DAYS";
const KEY_ACTIVE_DELETE: &str = "LEWO_RETENTION_ACTIVE_STORE_DELETION_DAYS";
const KEY_BACKUP_DELETE: &str = "LEWO_RETENTION_BACKUP_DELETION_DAYS";
const KEY_NON_REBIND: &str = "LEWO_RETENTION_DELETED_IDENTITY_NON_REBINDING_DAYS";
const KEY_CONTRACT_SUPPORT: &str = "LEWO_RETENTION_PREVIOUS_CONTRACT_MAJOR_SUPPORT_DAYS";
const KEY_SCREEN_CACHE: &str = "LEWO_RETENTION_SCREEN_DOCUMENT_CACHE_HOURS";
const KEY_OPERATION_VALIDITY: &str = "LEWO_RETENTION_OPERATION_VALIDITY_DAYS";

const KEY_EXPOSURE_ATTEMPTS: &str = "LEWO_EXPOSURE_RETRY_MAX_ATTEMPTS";
const KEY_EXPOSURE_WINDOW: &str = "LEWO_EXPOSURE_RETRY_WINDOW_DAYS";

const KEY_RATE_READS: &str = "LEWO_RATE_LIMIT_AUTH_READS_PER_MINUTE";
const KEY_RATE_MUTATIONS: &str = "LEWO_RATE_LIMIT_AUTH_MUTATIONS_PER_MINUTE";
const KEY_RATE_EVENTS: &str = "LEWO_RATE_LIMIT_AUTH_EVENTS_PER_MINUTE";
const KEY_RATE_PREAUTH: &str = "LEWO_RATE_LIMIT_PREAUTH_REQUESTS_PER_MINUTE";

const KEY_FIREBASE_PROJECT: &str = "LEWO_FIREBASE_PROJECT_ID";
const KEY_FIREBASE_ISSUER: &str = "LEWO_FIREBASE_ISSUER_URL";
const KEY_FIREBASE_CERTS: &str = "LEWO_FIREBASE_CERTIFICATES_URL";

const KEY_TRUSTED_PROXY: &str = "LEWO_TRUSTED_PROXY_PEER";

const KEY_DELETED_IDENTITY: &str = "LEWO_KEY_DELETED_IDENTITY_HMAC_PATH";
const KEY_OPERATION_DIGEST: &str = "LEWO_KEY_OPERATION_DIGEST_HMAC_PATH";
const KEY_EVENT_DIGEST: &str = "LEWO_KEY_EVENT_DIGEST_HMAC_PATH";
const KEY_TIMING_ANCHOR: &str = "LEWO_KEY_TIMING_ANCHOR_HMAC_PATH";

const KEY_CATALOGUE_REQUIRED: &str = "LEWO_CATALOGUE_ACTIVATION_REQUIRED";

const KEY_DB_IDENTITY: &str = "LEWO_DATABASE_IDENTITY_ACCESS_URL";
const KEY_DB_PROFILE: &str = "LEWO_DATABASE_LANGUAGE_PROFILE_URL";
const KEY_DB_ONBOARDING: &str = "LEWO_DATABASE_ONBOARDING_URL";
const KEY_DB_ACCOUNT_POLICY: &str = "LEWO_DATABASE_ACCOUNT_POLICY_URL";
const KEY_DB_MAX_CONN: &str = "LEWO_DATABASE_MAX_CONNECTIONS";
const KEY_DB_ACQUIRE: &str = "LEWO_DATABASE_ACQUIRE_TIMEOUT_SECS";
const KEY_DB_IDLE: &str = "LEWO_DATABASE_IDLE_TIMEOUT_SECS";
const KEY_DB_CONNECT: &str = "LEWO_DATABASE_CONNECT_TIMEOUT_SECS";

const KEY_STATIC_ROOT: &str = "LEWO_STATIC_ASSETS_ROOT";

const KEY_VOCABULARY_ENABLED: &str = "LEWO_VOCABULARY_ENABLED";
const KEY_DB_KNOWLEDGE: &str = "LEWO_DATABASE_KNOWLEDGE_URL";
const KEY_DB_LEARNING: &str = "LEWO_DATABASE_LEARNING_URL";
const KEY_KNOWLEDGE_SOURCES: &str = "LEWO_KNOWLEDGE_SOURCES";

const KEY_PREVIEW_LOGIN: &str = "LEWO_PREVIEW_LOGIN";
const KEY_PREVIEW_PASSWORD_SHA256: &str = "LEWO_PREVIEW_PASSWORD_SHA256";

impl RuntimeSettings {
    /// Load and validate settings from `source`, failing closed on any defect.
    pub fn load(source: &dyn SettingsSource) -> Result<Self, SettingsError> {
        let http_limits = HttpLimits {
            jwt_max_bytes: optional_u32_at_most(
                source,
                KEY_JWT_MAX,
                DEFAULT_JWT_MAX_BYTES,
                DEFAULT_JWT_MAX_BYTES,
            )?,
            profile_mutation_max_bytes: optional_u32_at_most(
                source,
                KEY_MUTATION_MAX,
                DEFAULT_PROFILE_MUTATION_MAX_BYTES,
                DEFAULT_PROFILE_MUTATION_MAX_BYTES,
            )?,
            screen_document_max_bytes: optional_u32_at_most(
                source,
                KEY_SCREEN_MAX,
                DEFAULT_SCREEN_DOCUMENT_MAX_BYTES,
                DEFAULT_SCREEN_DOCUMENT_MAX_BYTES,
            )?,
            event_envelope_max_bytes: optional_u32_at_most(
                source,
                KEY_EVENT_MAX,
                DEFAULT_EVENT_ENVELOPE_MAX_BYTES,
                DEFAULT_EVENT_ENVELOPE_MAX_BYTES,
            )?,
            max_target_languages: optional_u32_at_most(
                source,
                KEY_MAX_TARGETS,
                DEFAULT_MAX_TARGET_LANGUAGES,
                DEFAULT_MAX_TARGET_LANGUAGES,
            )?,
        };

        let retention = RetentionSettings {
            log_retention: days(
                optional_u64(source, KEY_LOG_RETENTION, DEFAULT_LOG_RETENTION_DAYS)?,
                KEY_LOG_RETENTION,
            )?,
            trace_retention: days(
                optional_u64(source, KEY_TRACE_RETENTION, DEFAULT_TRACE_RETENTION_DAYS)?,
                KEY_TRACE_RETENTION,
            )?,
            onboarding_analytics_retention: days(
                optional_u64(
                    source,
                    KEY_ONBOARDING_RETENTION,
                    DEFAULT_ONBOARDING_ANALYTICS_RETENTION_DAYS,
                )?,
                KEY_ONBOARDING_RETENTION,
            )?,
            security_audit_retention: days(
                optional_u64(
                    source,
                    KEY_AUDIT_RETENTION,
                    DEFAULT_SECURITY_AUDIT_RETENTION_DAYS,
                )?,
                KEY_AUDIT_RETENTION,
            )?,
            active_store_deletion_deadline: days(
                optional_u64(
                    source,
                    KEY_ACTIVE_DELETE,
                    DEFAULT_ACTIVE_STORE_DELETION_DAYS,
                )?,
                KEY_ACTIVE_DELETE,
            )?,
            backup_deletion_deadline: days(
                optional_u64(source, KEY_BACKUP_DELETE, DEFAULT_BACKUP_DELETION_DAYS)?,
                KEY_BACKUP_DELETE,
            )?,
            deleted_identity_non_rebinding: days(
                optional_u64(
                    source,
                    KEY_NON_REBIND,
                    DEFAULT_DELETED_IDENTITY_NON_REBINDING_DAYS,
                )?,
                KEY_NON_REBIND,
            )?,
            previous_contract_major_support: days(
                optional_u64(
                    source,
                    KEY_CONTRACT_SUPPORT,
                    DEFAULT_PREVIOUS_CONTRACT_MAJOR_SUPPORT_DAYS,
                )?,
                KEY_CONTRACT_SUPPORT,
            )?,
            screen_document_cache_lifetime: hours(
                optional_u64(
                    source,
                    KEY_SCREEN_CACHE,
                    DEFAULT_SCREEN_DOCUMENT_CACHE_HOURS,
                )?,
                KEY_SCREEN_CACHE,
            )?,
            operation_validity_lifetime: days(
                optional_u64(
                    source,
                    KEY_OPERATION_VALIDITY,
                    DEFAULT_OPERATION_VALIDITY_DAYS,
                )?,
                KEY_OPERATION_VALIDITY,
            )?,
        };

        let exposure_attempts = optional_u32_at_most(
            source,
            KEY_EXPOSURE_ATTEMPTS,
            DEFAULT_EXPOSURE_RETRY_ATTEMPTS,
            DEFAULT_EXPOSURE_RETRY_ATTEMPTS,
        )?;
        let exposure_window_days = optional_u64_at_most(
            source,
            KEY_EXPOSURE_WINDOW,
            DEFAULT_EXPOSURE_RETRY_WINDOW_DAYS,
            DEFAULT_EXPOSURE_RETRY_WINDOW_DAYS,
        )?;
        let exposure_retry = ExposureRetrySettings {
            max_attempts: exposure_attempts,
            window: days(exposure_window_days, KEY_EXPOSURE_WINDOW)?,
        };

        let rate_limits = RateLimitSettings {
            authenticated_reads_per_minute: optional_u32_at_most(
                source,
                KEY_RATE_READS,
                DEFAULT_AUTH_READS_PER_MINUTE,
                DEFAULT_AUTH_READS_PER_MINUTE,
            )?,
            authenticated_mutations_per_minute: optional_u32_at_most(
                source,
                KEY_RATE_MUTATIONS,
                DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
                DEFAULT_AUTH_MUTATIONS_PER_MINUTE,
            )?,
            authenticated_events_per_minute: optional_u32_at_most(
                source,
                KEY_RATE_EVENTS,
                DEFAULT_AUTH_EVENTS_PER_MINUTE,
                DEFAULT_AUTH_EVENTS_PER_MINUTE,
            )?,
            pre_authenticated_requests_per_minute: optional_u32_at_most(
                source,
                KEY_RATE_PREAUTH,
                DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
                DEFAULT_PREAUTH_REQUESTS_PER_MINUTE,
            )?,
        };

        let project_id =
            validate_firebase_project_id(require_nonempty(source, KEY_FIREBASE_PROJECT)?)?;
        let certificates_url = parse_firebase_certificates_url(
            source
                .get(KEY_FIREBASE_CERTS)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_FIREBASE_CERTIFICATES_URL.to_owned()),
        )?;
        let issuer_url = match source.get(KEY_FIREBASE_ISSUER) {
            Some(raw) if !raw.trim().is_empty() => parse_https_url(raw, KEY_FIREBASE_ISSUER)?,
            _ => parse_https_url(
                format!("https://securetoken.google.com/{project_id}"),
                KEY_FIREBASE_ISSUER,
            )?,
        };
        let firebase_trust = FirebaseTrustSettings {
            project_id,
            issuer_url,
            certificates_url,
        };

        let trusted_proxy = TrustedProxySettings {
            peer: parse_trusted_proxy(require_nonempty(source, KEY_TRUSTED_PROXY)?)?,
        };

        let key_material = KeyMaterialSettings {
            deleted_identity_hmac_path: require_absolute_path(source, KEY_DELETED_IDENTITY)?,
            operation_digest_hmac_path: require_absolute_path(source, KEY_OPERATION_DIGEST)?,
            event_digest_hmac_path: require_absolute_path(source, KEY_EVENT_DIGEST)?,
            timing_anchor_hmac_path: require_absolute_path(source, KEY_TIMING_ANCHOR)?,
        };
        ensure_distinct_key_paths(&key_material)?;

        let catalogue = CatalogueSettings {
            activation_required: optional_bool(source, KEY_CATALOGUE_REQUIRED, true)?,
        };

        let identity_access =
            parse_database_url(require_nonempty(source, KEY_DB_IDENTITY)?, KEY_DB_IDENTITY)?;
        let language_profile =
            parse_database_url(require_nonempty(source, KEY_DB_PROFILE)?, KEY_DB_PROFILE)?;
        let onboarding = parse_database_url(
            require_nonempty(source, KEY_DB_ONBOARDING)?,
            KEY_DB_ONBOARDING,
        )?;
        ensure_distinct_database_roles(&identity_access, &language_profile, &onboarding)?;
        let account_policy = parse_database_url(
            require_nonempty(source, KEY_DB_ACCOUNT_POLICY)?,
            KEY_DB_ACCOUNT_POLICY,
        )?;
        for other in [&identity_access, &language_profile, &onboarding] {
            if account_policy.url == other.url {
                return Err(SettingsError::Invalid {
                    setting: KEY_DB_ACCOUNT_POLICY,
                    reason: "database connection URLs must be distinct",
                });
            }
            if account_policy.role_username == other.role_username {
                return Err(SettingsError::Invalid {
                    setting: KEY_DB_ACCOUNT_POLICY,
                    reason: "database runtime role usernames must be distinct",
                });
            }
        }

        let database = DatabaseSettings {
            account_policy,
            identity_access,
            language_profile,
            onboarding,
            max_connections: optional_u32(source, KEY_DB_MAX_CONN, DEFAULT_DB_MAX_CONNECTIONS)?,
            acquire_timeout: secs(
                optional_u64(source, KEY_DB_ACQUIRE, DEFAULT_DB_ACQUIRE_TIMEOUT_SECS)?,
                KEY_DB_ACQUIRE,
            )?,
            idle_timeout: secs(
                optional_u64(source, KEY_DB_IDLE, DEFAULT_DB_IDLE_TIMEOUT_SECS)?,
                KEY_DB_IDLE,
            )?,
            connect_timeout: secs(
                optional_u64(source, KEY_DB_CONNECT, DEFAULT_DB_CONNECT_TIMEOUT_SECS)?,
                KEY_DB_CONNECT,
            )?,
        };
        validate_positive_u32(database.max_connections, KEY_DB_MAX_CONN)?;
        if database.max_connections > 1_000 {
            return Err(SettingsError::Invalid {
                setting: KEY_DB_MAX_CONN,
                reason: "out of range",
            });
        }

        let static_assets = StaticAssetsSettings {
            root: require_absolute_path(source, KEY_STATIC_ROOT)?,
        };

        let vocabulary_enabled = optional_bool(source, KEY_VOCABULARY_ENABLED, false)?;
        let vocabulary = if vocabulary_enabled {
            Some(load_vocabulary_settings(source, &database)?)
        } else {
            None
        };

        let preview = load_preview_settings(source)?;

        Ok(Self {
            http_limits,
            retention,
            exposure_retry,
            rate_limits,
            firebase_trust,
            trusted_proxy,
            key_material,
            catalogue,
            database,
            static_assets,
            vocabulary_enabled,
            vocabulary,
            preview,
        })
    }
}

/// FR-001: on when both values are set, off when both are absent or empty. One
/// without the other, a long login or a malformed hash stops the start. Errors name
/// the setting only, never its value. Only an absent or zero-length value counts as
/// empty; values are validated and kept exactly as given, without trimming.
fn load_preview_settings(
    source: &dyn SettingsSource,
) -> Result<Option<PreviewSettings>, SettingsError> {
    let read = |key| source.get(key).filter(|value: &String| !value.is_empty());
    let (login, hash) = match (read(KEY_PREVIEW_LOGIN), read(KEY_PREVIEW_PASSWORD_SHA256)) {
        (None, None) => return Ok(None),
        (Some(login), Some(hash)) => (login, hash),
        (Some(_), None) => {
            return Err(SettingsError::Invalid {
                setting: KEY_PREVIEW_PASSWORD_SHA256,
                reason: "required when LEWO_PREVIEW_LOGIN is set",
            });
        }
        (None, Some(_)) => {
            return Err(SettingsError::Invalid {
                setting: KEY_PREVIEW_LOGIN,
                reason: "required when LEWO_PREVIEW_PASSWORD_SHA256 is set",
            });
        }
    };
    if login.chars().count() > PREVIEW_LOGIN_MAX_CHARS {
        return Err(SettingsError::Invalid {
            setting: KEY_PREVIEW_LOGIN,
            reason: "longer than 64 characters",
        });
    }
    let password_sha256 = decode_lowercase_sha256_hex(&hash).ok_or(SettingsError::Invalid {
        setting: KEY_PREVIEW_PASSWORD_SHA256,
        reason: "must be 64 lowercase hexadecimal characters",
    })?;
    Ok(Some(PreviewSettings {
        login,
        password_sha256,
    }))
}

pub(crate) fn decode_lowercase_sha256_hex(raw: &str) -> Option<[u8; 32]> {
    let bytes = raw.as_bytes();
    if bytes.len() != 64
        || !bytes
            .iter()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b))
    {
        return None;
    }
    let mut out = [0_u8; 32];
    for (slot, [hi, lo]) in out.iter_mut().zip(bytes.as_chunks::<2>().0) {
        *slot = (hex_nibble(*hi)? << 4) | hex_nibble(*lo)?;
    }
    Some(out)
}

/// Vocabulary pools need their own runtime roles, distinct from the other four.
fn load_vocabulary_settings(
    source: &dyn SettingsSource,
    database: &DatabaseSettings,
) -> Result<VocabularySettings, SettingsError> {
    let knowledge_database = parse_database_url(
        require_nonempty(source, KEY_DB_KNOWLEDGE)?,
        KEY_DB_KNOWLEDGE,
    )?;
    let learning_database =
        parse_database_url(require_nonempty(source, KEY_DB_LEARNING)?, KEY_DB_LEARNING)?;
    let others = [
        &database.account_policy,
        &database.identity_access,
        &database.language_profile,
        &database.onboarding,
        &knowledge_database,
    ];
    for (key, secret, others) in [
        (KEY_DB_KNOWLEDGE, &knowledge_database, &others[..4]),
        (KEY_DB_LEARNING, &learning_database, &others[..]),
    ] {
        if others
            .iter()
            .any(|other| other.url == secret.url || other.role_username == secret.role_username)
        {
            return Err(SettingsError::Invalid {
                setting: key,
                reason: "database runtime roles must be distinct",
            });
        }
    }
    Ok(VocabularySettings {
        knowledge_database,
        learning_database,
        knowledge_sources: source.get(KEY_KNOWLEDGE_SOURCES),
    })
}

fn require_nonempty(
    source: &dyn SettingsSource,
    key: &'static str,
) -> Result<String, SettingsError> {
    match source.get(key) {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        Some(_) => Err(SettingsError::Invalid {
            setting: key,
            reason: "must not be empty",
        }),
        None => Err(SettingsError::Missing(key)),
    }
}

fn require_absolute_path(
    source: &dyn SettingsSource,
    key: &'static str,
) -> Result<PathBuf, SettingsError> {
    let path = PathBuf::from(require_nonempty(source, key)?);
    let normalized = normalize_absolute_path(&path, key)?;
    Ok(PathBuf::from(normalized))
}

fn ensure_distinct_key_paths(keys: &KeyMaterialSettings) -> Result<(), SettingsError> {
    let paths = [
        (
            KEY_DELETED_IDENTITY,
            keys.deleted_identity_hmac_path.as_path(),
        ),
        (
            KEY_OPERATION_DIGEST,
            keys.operation_digest_hmac_path.as_path(),
        ),
        (KEY_EVENT_DIGEST, keys.event_digest_hmac_path.as_path()),
        (KEY_TIMING_ANCHOR, keys.timing_anchor_hmac_path.as_path()),
    ];
    let mut seen = HashSet::new();
    for (setting, path) in paths {
        let normalized = normalize_absolute_path(path, setting)?;
        if !seen.insert(normalized) {
            return Err(SettingsError::Invalid {
                setting,
                reason: "purpose-separated key paths must be unique",
            });
        }
    }
    Ok(())
}

/// Lexical absolute-path normalization for uniqueness (no filesystem access).
fn normalize_absolute_path(path: &Path, setting: &'static str) -> Result<String, SettingsError> {
    if !path.is_absolute() {
        return Err(SettingsError::Invalid {
            setting,
            reason: "must be an absolute path",
        });
    }
    let mut normals = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::Prefix(_) | std::path::Component::RootDir => {}
            std::path::Component::CurDir => {
                return Err(SettingsError::Invalid {
                    setting,
                    reason: "must not contain current-directory segments",
                });
            }
            std::path::Component::ParentDir => {
                return Err(SettingsError::Invalid {
                    setting,
                    reason: "must not contain parent-directory segments",
                });
            }
            std::path::Component::Normal(part) => {
                if part.is_empty() {
                    continue;
                }
                normals.push(part.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    if normals.is_empty() {
        return Err(SettingsError::Invalid {
            setting,
            reason: "path must not be root-only",
        });
    }
    Ok(format!("/{}", normals.join("/")))
}

fn optional_u32(
    source: &dyn SettingsSource,
    key: &'static str,
    default: u32,
) -> Result<u32, SettingsError> {
    match source.get(key) {
        None => Ok(default),
        Some(raw) if raw.trim().is_empty() => Err(SettingsError::Invalid {
            setting: key,
            reason: "must not be empty",
        }),
        Some(raw) => raw
            .trim()
            .parse::<u32>()
            .map_err(|_| SettingsError::Invalid {
                setting: key,
                reason: "invalid number",
            }),
    }
}

fn optional_u32_at_most(
    source: &dyn SettingsSource,
    key: &'static str,
    default: u32,
    ceiling: u32,
) -> Result<u32, SettingsError> {
    let value = optional_u32(source, key, default)?;
    if value == 0 || value > ceiling {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "out of range",
        });
    }
    Ok(value)
}

fn optional_u64_at_most(
    source: &dyn SettingsSource,
    key: &'static str,
    default: u64,
    ceiling: u64,
) -> Result<u64, SettingsError> {
    let value = optional_u64(source, key, default)?;
    if value == 0 || value > ceiling {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "out of range",
        });
    }
    Ok(value)
}

fn optional_u64(
    source: &dyn SettingsSource,
    key: &'static str,
    default: u64,
) -> Result<u64, SettingsError> {
    match source.get(key) {
        None => Ok(default),
        Some(raw) if raw.trim().is_empty() => Err(SettingsError::Invalid {
            setting: key,
            reason: "must not be empty",
        }),
        Some(raw) => raw
            .trim()
            .parse::<u64>()
            .map_err(|_| SettingsError::Invalid {
                setting: key,
                reason: "invalid number",
            }),
    }
}

fn optional_bool(
    source: &dyn SettingsSource,
    key: &'static str,
    default: bool,
) -> Result<bool, SettingsError> {
    match source.get(key) {
        None => Ok(default),
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Ok(true),
            "0" | "false" | "no" => Ok(false),
            "" => Err(SettingsError::Invalid {
                setting: key,
                reason: "must not be empty",
            }),
            _ => Err(SettingsError::Invalid {
                setting: key,
                reason: "invalid boolean",
            }),
        },
    }
}

fn validate_positive_u32(value: u32, key: &'static str) -> Result<(), SettingsError> {
    if value == 0 {
        Err(SettingsError::Invalid {
            setting: key,
            reason: "must be greater than zero",
        })
    } else {
        Ok(())
    }
}

fn days(value: u64, key: &'static str) -> Result<Duration, SettingsError> {
    if value == 0 {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "duration must be greater than zero",
        });
    }
    let secs = value
        .checked_mul(24 * 60 * 60)
        .ok_or(SettingsError::Invalid {
            setting: key,
            reason: "duration out of range",
        })?;
    Ok(Duration::from_secs(secs))
}

fn hours(value: u64, key: &'static str) -> Result<Duration, SettingsError> {
    if value == 0 {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "duration must be greater than zero",
        });
    }
    let secs = value.checked_mul(60 * 60).ok_or(SettingsError::Invalid {
        setting: key,
        reason: "duration out of range",
    })?;
    Ok(Duration::from_secs(secs))
}

fn secs(value: u64, key: &'static str) -> Result<Duration, SettingsError> {
    if value == 0 {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "duration must be greater than zero",
        });
    }
    Ok(Duration::from_secs(value))
}

fn validate_firebase_project_id(raw: String) -> Result<String, SettingsError> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(SettingsError::Invalid {
            setting: KEY_FIREBASE_PROJECT,
            reason: "must not be empty",
        });
    }
    if id.len() > 128 {
        return Err(SettingsError::Invalid {
            setting: KEY_FIREBASE_PROJECT,
            reason: "out of range",
        });
    }
    let bytes = id.as_bytes();
    let first = bytes[0];
    let last = bytes[bytes.len() - 1];
    if !first.is_ascii_alphanumeric() || !last.is_ascii_alphanumeric() {
        return Err(SettingsError::Invalid {
            setting: KEY_FIREBASE_PROJECT,
            reason: "invalid project identifier",
        });
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(SettingsError::Invalid {
            setting: KEY_FIREBASE_PROJECT,
            reason: "invalid project identifier",
        });
    }
    Ok(id.to_owned())
}

fn parse_https_url(raw: String, key: &'static str) -> Result<Url, SettingsError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "must not be empty",
        });
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "contains control characters",
        });
    }
    let url = Url::parse(trimmed).map_err(|_| SettingsError::Invalid {
        setting: key,
        reason: "malformed URL",
    })?;
    if url.scheme() != "https" {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "must use https",
        });
    }
    if url.host_str().is_none() {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "missing host",
        });
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "userinfo is not allowed",
        });
    }
    if url.fragment().is_some() {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "fragment is not allowed",
        });
    }
    if url.query().is_some() {
        return Err(SettingsError::Invalid {
            setting: key,
            reason: "query is not allowed",
        });
    }
    Ok(url)
}

fn parse_firebase_certificates_url(raw: String) -> Result<Url, SettingsError> {
    if raw != DEFAULT_FIREBASE_CERTIFICATES_URL {
        return Err(SettingsError::Invalid {
            setting: KEY_FIREBASE_CERTS,
            reason: "must equal the approved Firebase certificate endpoint",
        });
    }
    parse_https_url(raw, KEY_FIREBASE_CERTS)
}

fn parse_trusted_proxy(raw: String) -> Result<TrustedProxyPeer, SettingsError> {
    let trimmed = raw.trim();
    if let Ok(ip) = IpAddr::from_str(trimmed) {
        return Ok(TrustedProxyPeer::Ip(ip));
    }
    if let Ok(addr) = SocketAddr::from_str(trimmed) {
        return Ok(TrustedProxyPeer::Socket(addr));
    }
    Err(SettingsError::Invalid {
        setting: KEY_TRUSTED_PROXY,
        reason: "malformed IP or socket address",
    })
}

fn parse_database_url(
    raw: String,
    setting: &'static str,
) -> Result<DatabaseConnectionSecret, SettingsError> {
    let trimmed = raw.trim();
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(SettingsError::Invalid {
            setting,
            reason: "malformed database URL",
        });
    }
    let url = Url::parse(trimmed).map_err(|_| SettingsError::Invalid {
        setting,
        reason: "malformed database URL",
    })?;
    match url.scheme() {
        "postgres" | "postgresql" => {}
        _ => {
            return Err(SettingsError::Invalid {
                setting,
                reason: "unsupported database URL scheme",
            });
        }
    }
    if url.host_str().is_none() {
        return Err(SettingsError::Invalid {
            setting,
            reason: "malformed database URL",
        });
    }
    let role_username = canonical_database_role_username(trimmed, setting)?;
    Ok(DatabaseConnectionSecret {
        url: trimmed.to_owned(),
        role_username,
    })
}

fn canonical_database_role_username(
    raw_url: &str,
    setting: &'static str,
) -> Result<String, SettingsError> {
    let Some(encoded) = extract_raw_username(raw_url) else {
        return Err(SettingsError::Invalid {
            setting,
            reason: "database role username is required",
        });
    };
    if encoded.is_empty() {
        return Err(SettingsError::Invalid {
            setting,
            reason: "database role username is required",
        });
    }
    let decoded = percent_decode_username(encoded).ok_or(SettingsError::Invalid {
        setting,
        reason: "malformed username encoding",
    })?;
    if decoded.is_empty() {
        return Err(SettingsError::Invalid {
            setting,
            reason: "database role username is required",
        });
    }
    if decoded.contains('\0') || decoded.chars().any(|c| c.is_control()) {
        return Err(SettingsError::Invalid {
            setting,
            reason: "invalid database role username",
        });
    }
    validate_unquoted_runtime_role(&decoded, setting)?;
    Ok(decoded)
}

fn extract_raw_username(raw_url: &str) -> Option<&str> {
    let rest = raw_url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let (userinfo, _) = authority.split_once('@')?;
    Some(userinfo.split(':').next().unwrap_or(userinfo))
}

fn validate_unquoted_runtime_role(role: &str, setting: &'static str) -> Result<(), SettingsError> {
    let bytes = role.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return Err(SettingsError::Invalid {
            setting,
            reason: "invalid database role username",
        });
    }
    if !(bytes[0].is_ascii_lowercase()) {
        return Err(SettingsError::Invalid {
            setting,
            reason: "invalid database role username",
        });
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
    {
        return Err(SettingsError::Invalid {
            setting,
            reason: "invalid database role username",
        });
    }
    Ok(())
}

fn percent_decode_username(encoded: &str) -> Option<String> {
    let mut out = Vec::with_capacity(encoded.len());
    let bytes = encoded.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return None;
                }
                let hi = hex_nibble(bytes[i + 1])?;
                let lo = hex_nibble(bytes[i + 2])?;
                out.push((hi << 4) | lo);
                i += 3;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn ensure_distinct_database_roles(
    identity: &DatabaseConnectionSecret,
    profile: &DatabaseConnectionSecret,
    onboarding: &DatabaseConnectionSecret,
) -> Result<(), SettingsError> {
    if identity.url == profile.url
        || identity.url == onboarding.url
        || profile.url == onboarding.url
    {
        return Err(SettingsError::Invalid {
            setting: KEY_DB_IDENTITY,
            reason: "database connection URLs must be distinct",
        });
    }
    if identity.role_username == profile.role_username
        || identity.role_username == onboarding.role_username
        || profile.role_username == onboarding.role_username
    {
        return Err(SettingsError::Invalid {
            setting: KEY_DB_IDENTITY,
            reason: "database runtime role usernames must be distinct",
        });
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn injected_map_settings_for_unit_tests() -> MapSettingsSource {
    MapSettingsSource::new()
        .with(
            KEY_DB_ACCOUNT_POLICY,
            "postgres://account_policy_runtime:unit-secret@127.0.0.1/lewo",
        )
        .with(KEY_FIREBASE_PROJECT, "demo-project")
        .with(KEY_TRUSTED_PROXY, "203.0.113.10")
        .with(KEY_DELETED_IDENTITY, "/secrets/deleted-identity.hmac")
        .with(KEY_OPERATION_DIGEST, "/secrets/operation-digest.hmac")
        .with(KEY_EVENT_DIGEST, "/secrets/event-digest.hmac")
        .with(KEY_TIMING_ANCHOR, "/secrets/timing-anchor.hmac")
        .with(
            KEY_DB_IDENTITY,
            "postgres://identity_role:unit-test-secret-a@127.0.0.1:5432/lewo",
        )
        .with(
            KEY_DB_PROFILE,
            "postgres://profile_role:unit-test-secret-b@127.0.0.1:5432/lewo",
        )
        .with(
            KEY_DB_ONBOARDING,
            "postgres://onboarding_role:unit-test-secret-c@127.0.0.1:5432/lewo",
        )
        .with(KEY_STATIC_ROOT, "/var/lewo/web/dist")
}

#[cfg(test)]
mod fourth_runtime_pool_tests {
    use super::*;

    fn source_without_account_policy_url() -> MapSettingsSource {
        MapSettingsSource::new()
            .with(KEY_FIREBASE_PROJECT, "demo-project")
            .with(KEY_TRUSTED_PROXY, "203.0.113.10")
            .with(KEY_DELETED_IDENTITY, "/secrets/deleted-identity.hmac")
            .with(KEY_OPERATION_DIGEST, "/secrets/operation-digest.hmac")
            .with(KEY_EVENT_DIGEST, "/secrets/event-digest.hmac")
            .with(KEY_TIMING_ANCHOR, "/secrets/timing-anchor.hmac")
            .with(
                KEY_DB_IDENTITY,
                "postgres://identity_role:unit-test-secret-a@127.0.0.1:5432/lewo",
            )
            .with(
                KEY_DB_PROFILE,
                "postgres://profile_role:unit-test-secret-b@127.0.0.1:5432/lewo",
            )
            .with(
                KEY_DB_ONBOARDING,
                "postgres://onboarding_role:unit-test-secret-c@127.0.0.1:5432/lewo",
            )
            .with(KEY_STATIC_ROOT, "/var/lewo/web/dist")
    }

    #[test]
    fn missing_account_policy_database_url_fails_closed() {
        let err = RuntimeSettings::load(&source_without_account_policy_url())
            .expect_err("fourth pool URL is required");
        assert_eq!(err, SettingsError::Missing(KEY_DB_ACCOUNT_POLICY));
        let msg = err.to_string();
        assert!(!msg.contains("postgres://"));
        assert!(!msg.contains("unit-test-secret"));
    }

    #[test]
    fn empty_account_policy_database_url_fails_closed() {
        let mut source = injected_map_settings_for_unit_tests();
        source.insert(KEY_DB_ACCOUNT_POLICY, "   ");
        let err = RuntimeSettings::load(&source).expect_err("empty fourth pool URL");
        assert_eq!(
            err,
            SettingsError::Invalid {
                setting: KEY_DB_ACCOUNT_POLICY,
                reason: "must not be empty",
            }
        );
    }

    #[test]
    fn account_policy_runtime_role_must_be_distinct() {
        let mut source = injected_map_settings_for_unit_tests();
        source.insert(
            KEY_DB_ACCOUNT_POLICY,
            "postgres://identity_role:other-secret@127.0.0.1:5432/lewo",
        );
        let err = RuntimeSettings::load(&source).expect_err("duplicate fourth role");
        assert_eq!(
            err,
            SettingsError::Invalid {
                setting: KEY_DB_ACCOUNT_POLICY,
                reason: "database runtime role usernames must be distinct",
            }
        );
        let msg = err.to_string();
        assert!(!msg.contains("identity_role"));
        assert!(!msg.contains("other-secret"));
        assert!(!msg.contains("postgres://"));
    }

    #[test]
    fn account_policy_connection_url_must_be_distinct() {
        let mut source = injected_map_settings_for_unit_tests();
        source.insert(
            KEY_DB_ACCOUNT_POLICY,
            "postgres://identity_role:unit-test-secret-a@127.0.0.1:5432/lewo",
        );
        let err = RuntimeSettings::load(&source).expect_err("duplicate fourth URL");
        assert_eq!(
            err,
            SettingsError::Invalid {
                setting: KEY_DB_ACCOUNT_POLICY,
                reason: "database connection URLs must be distinct",
            }
        );
        let msg = err.to_string();
        assert!(!msg.contains("unit-test-secret-a"));
        assert!(!msg.contains("postgres://"));
    }

    #[test]
    fn loaded_settings_keep_four_redacted_database_capabilities() {
        let settings =
            RuntimeSettings::load(&injected_map_settings_for_unit_tests()).expect("settings");
        let debug = format!("{:?}", settings.database);
        assert!(debug.contains("account_policy"));
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("unit-secret"));
        assert!(!debug.contains("account_policy_runtime"));
        assert!(!debug.contains("postgres://"));
        assert!(!debug.contains("authDomain"));
        assert!(!debug.contains("service-account"));
    }

    #[test]
    fn vocabulary_flag_defaults_to_off_and_parses_booleans() {
        let settings =
            RuntimeSettings::load(&injected_map_settings_for_unit_tests()).expect("settings");
        assert!(!settings.vocabulary_enabled);
        assert!(settings.vocabulary.is_none());

        let mut source = injected_map_settings_for_unit_tests();
        source.insert(KEY_VOCABULARY_ENABLED, "true");
        assert_eq!(
            RuntimeSettings::load(&source),
            Err(SettingsError::Missing(KEY_DB_KNOWLEDGE))
        );
        source.insert(
            KEY_DB_KNOWLEDGE,
            "postgres://knowledge_role:unit-test-secret-d@127.0.0.1:5432/lewo",
        );
        source.insert(
            KEY_DB_LEARNING,
            "postgres://profile_role:unit-test-secret-b@127.0.0.1:5432/lewo",
        );
        assert!(RuntimeSettings::load(&source).is_err(), "shared role");
        source.insert(
            KEY_DB_LEARNING,
            "postgres://learning_role:unit-test-secret-e@127.0.0.1:5432/lewo",
        );
        let on = RuntimeSettings::load(&source).expect("on");
        assert!(on.vocabulary_enabled);
        let vocabulary = on.vocabulary.expect("vocabulary settings");
        assert_eq!(vocabulary.knowledge_sources, None);
        assert!(!format!("{vocabulary:?}").contains("unit-test-secret"));

        source.insert(KEY_VOCABULARY_ENABLED, "maybe");
        assert!(RuntimeSettings::load(&source).is_err());
    }
}

#[cfg(test)]
mod preview_settings_tests {
    use super::*;

    const LOGIN: &str = "preview-unit-login";
    const HASH: &str = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";

    fn load_with(
        login: Option<&str>,
        hash: Option<&str>,
    ) -> Result<RuntimeSettings, SettingsError> {
        let mut source = injected_map_settings_for_unit_tests();
        if let Some(login) = login {
            source.insert(KEY_PREVIEW_LOGIN, login);
        }
        if let Some(hash) = hash {
            source.insert(KEY_PREVIEW_PASSWORD_SHA256, hash);
        }
        RuntimeSettings::load(&source)
    }

    fn assert_refused(
        login: Option<&str>,
        hash: Option<&str>,
        setting: &'static str,
        reason: &'static str,
    ) {
        let err = load_with(login, hash).expect_err("refused preview setting");
        assert_eq!(err, SettingsError::Invalid { setting, reason });
        let shown = format!("{err} {err:?}");
        for value in [login, hash].into_iter().flatten().map(str::trim) {
            assert!(
                value.is_empty() || !shown.contains(value),
                "error shows a value"
            );
        }
    }

    #[test]
    fn preview_is_on_when_both_values_are_set() {
        let settings = load_with(Some(LOGIN), Some(HASH)).expect("preview on");
        let preview = settings.preview.as_ref().expect("preview settings");
        assert_eq!(preview.login(), LOGIN);
        assert_eq!(preview.password_sha256()[0], 0x9f);
        assert_eq!(preview.password_sha256()[31], 0x08);

        let shown = format!("{settings:?}");
        assert!(shown.contains("PreviewSettings(REDACTED)"));
        assert!(!shown.contains(LOGIN));
        assert!(!shown.contains(HASH));
    }

    #[test]
    fn preview_is_off_when_both_values_are_absent_or_empty() {
        for (login, hash) in [
            (None, None),
            (Some(""), Some("")),
            (Some(""), None),
            (None, Some("")),
        ] {
            let settings = load_with(login, hash).expect("preview off");
            assert!(settings.preview.is_none());
        }
    }

    #[test]
    fn one_value_without_the_other_stops_the_start() {
        for login in [LOGIN, "  "] {
            for hash in [None, Some("")] {
                assert_refused(
                    Some(login),
                    hash,
                    KEY_PREVIEW_PASSWORD_SHA256,
                    "required when LEWO_PREVIEW_LOGIN is set",
                );
            }
        }
        for login in [None, Some("")] {
            assert_refused(
                login,
                Some(HASH),
                KEY_PREVIEW_LOGIN,
                "required when LEWO_PREVIEW_PASSWORD_SHA256 is set",
            );
        }
    }

    #[test]
    fn login_longer_than_64_characters_stops_the_start() {
        let longest = "л".repeat(PREVIEW_LOGIN_MAX_CHARS);
        let settings = load_with(Some(&longest), Some(HASH)).expect("64 characters");
        assert_eq!(settings.preview.expect("preview").login(), longest);

        for too_long in [
            format!("{longest}x"),
            format!("{longest} "),
            format!(" {longest}"),
            format!("{longest}\n"),
        ] {
            assert_refused(
                Some(&too_long),
                Some(HASH),
                KEY_PREVIEW_LOGIN,
                "longer than 64 characters",
            );
        }
    }

    #[test]
    fn login_is_kept_exactly_without_trimming() {
        let padded = format!(" {LOGIN} ");
        let settings = load_with(Some(&padded), Some(HASH)).expect("preview on");
        assert_eq!(settings.preview.expect("preview").login(), padded);
    }

    #[test]
    fn malformed_password_hash_stops_the_start() {
        let uppercase = HASH.to_ascii_uppercase();
        let short = &HASH[..63];
        let long = format!("{HASH}0");
        let not_hex = format!("{}g", &HASH[..63]);
        let inner_space = format!("{} {}", &HASH[..32], &HASH[33..]);
        let trailing_newline = format!("{HASH}\n");
        let leading_space = format!(" {HASH}");
        let trailing_space = format!("{HASH} ");
        for hash in [
            uppercase.as_str(),
            short,
            long.as_str(),
            not_hex.as_str(),
            inner_space.as_str(),
            trailing_newline.as_str(),
            leading_space.as_str(),
            trailing_space.as_str(),
            "  ",
        ] {
            assert_refused(
                Some(LOGIN),
                Some(hash),
                KEY_PREVIEW_PASSWORD_SHA256,
                "must be 64 lowercase hexadecimal characters",
            );
        }
    }
}
