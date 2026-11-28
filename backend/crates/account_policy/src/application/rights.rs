//! Owner-scoped export/deletion and time-based retention contributions (FR-016).
//!
//! Module contribution only; account lifecycle/intake authorization belongs to its
//! caller. Persistence stays behind ports: this layer never issues SQL, imports SQLx,
//! or looks up another owner. HMAC secrets, operator attribution, and other owners'
//! rows cannot be represented on the public contribution. Evidence is not expired by
//! time; that inventory remains an owner production gate (threat-privacy.md).

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::{Map, Value};
use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use super::PolicyError;

const PRINCIPAL_KEY_PREFIX: &str = "ap1:";
const PRINCIPAL_DIGEST_HEX_LEN: usize = 64;
const FORBIDDEN_EXPORT_FIELDS: &[&str] = &[
    "principal_key",
    "operator_id",
    "reason",
    "secret",
    "token",
    "hmac",
    "key_material",
];

/// Approved security-audit retention used as the default cleanup horizon.
/// Composition supplies the centrally configured value.
pub const DEFAULT_SECURITY_AUDIT_RETENTION_MICROS: i64 = 365 * 24 * 60 * 60 * 1_000_000;

/// Bounded, identifier-free instruction to run one retention batch.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CleanupRetentionCommand {
    batch_limit: u32,
}

impl CleanupRetentionCommand {
    #[must_use]
    pub const fn new(batch_limit: u32) -> Self {
        Self { batch_limit }
    }

    #[must_use]
    pub const fn batch_limit(self) -> u32 {
        self.batch_limit
    }
}

impl fmt::Debug for CleanupRetentionCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CleanupRetentionCommand")
            .field("batch_limit", &self.batch_limit)
            .finish()
    }
}

/// Identifier-free result of one security-audit retention batch.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RetentionBatchOutcome {
    deleted_count: u64,
}

impl RetentionBatchOutcome {
    #[must_use]
    pub const fn new(deleted_count: u64) -> Self {
        Self { deleted_count }
    }

    #[must_use]
    pub const fn deleted_count(self) -> u64 {
        self.deleted_count
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.deleted_count == 0
    }
}

impl fmt::Debug for RetentionBatchOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RetentionBatchOutcome")
            .field("deleted_count", &self.deleted_count)
            .finish()
    }
}

/// Identifier-free result of one account-policy cleanup batch.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PolicyCleanupOutcome {
    audits: RetentionBatchOutcome,
}

impl PolicyCleanupOutcome {
    #[must_use]
    pub const fn audits(self) -> RetentionBatchOutcome {
        self.audits
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.audits.is_empty()
    }
}

impl fmt::Debug for PolicyCleanupOutcome {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PolicyCleanupOutcome")
            .field("audits_deleted", &self.audits.deleted_count())
            .finish()
    }
}

/// Idempotent owner-deletion result. Unknown owners are already-cleaned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeletionCleanupOutcome {
    Cleaned,
    AlreadyCleaned,
}

/// Persistence failures. Credential-safe: no subject, token, or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PolicyRightsRepositoryError {
    #[error("account policy rights repository is unavailable")]
    Unavailable,
    #[error("stored account policy rights state is invalid")]
    CorruptStoredState,
    #[error("account policy rights batch limit is invalid")]
    InvalidBatchLimit,
}

/// Owner-scoped persistence for one principal digest.
///
/// Implementations MUST look up solely by the supplied principal key, return only that
/// owner's personal rows, omit secrets and operator attribution, and treat a repeated
/// erase as success.
#[async_trait]
pub trait PolicyOwnerRightsRepository: Send + Sync {
    async fn load_owned_export(
        &self,
        principal_key: &str,
    ) -> Result<Value, PolicyRightsRepositoryError>;

    async fn erase_owned(&self, principal_key: &str) -> Result<u64, PolicyRightsRepositoryError>;
}

/// Time-based cleanup persistence. Never looks up an owner or expires evidence.
#[async_trait]
pub trait PolicyRetentionRepository: Send + Sync {
    async fn expire_security_audits(
        &self,
        occurred_at_cutoff: ServerInstant,
        batch_limit: u32,
    ) -> Result<RetentionBatchOutcome, PolicyRightsRepositoryError>;
}

/// Owner export and deletion contribution constructed by the module interface.
#[derive(Clone)]
pub struct PolicyDataRights {
    owners: Arc<dyn PolicyOwnerRightsRepository>,
}

impl PolicyDataRights {
    #[must_use]
    pub fn new(owners: Arc<dyn PolicyOwnerRightsRepository>) -> Self {
        Self { owners }
    }

    /// Load personal-data contribution for one owner. Empty JSON is success.
    pub async fn export(&self, principal_key: &str) -> Result<Value, PolicyError> {
        if !principal_key_is_bounded(principal_key) {
            return Err(PolicyError::InvalidRequest);
        }
        let raw = self
            .owners
            .load_owned_export(principal_key)
            .await
            .map_err(map_owner_error)?;
        sanitize_export(raw)
    }

    /// Erase or de-identify one owner's personal rows. Idempotent and non-enumerating.
    pub async fn erase(&self, principal_key: &str) -> Result<DeletionCleanupOutcome, PolicyError> {
        if !principal_key_is_bounded(principal_key) {
            return Err(PolicyError::InvalidRequest);
        }
        let removed = self
            .owners
            .erase_owned(principal_key)
            .await
            .map_err(map_owner_error)?;
        Ok(if removed == 0 {
            DeletionCleanupOutcome::AlreadyCleaned
        } else {
            DeletionCleanupOutcome::Cleaned
        })
    }
}

impl fmt::Debug for PolicyDataRights {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PolicyDataRights")
            .field("owners", &"PolicyOwnerRightsRepository(REDACTED)")
            .finish()
    }
}

/// Fail-closed retention errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CleanupRetentionError {
    #[error("account policy cleanup retention horizon is invalid")]
    InvalidRetentionHorizon,
    #[error("account policy cleanup batch limit is invalid")]
    InvalidBatchLimit,
    #[error("account policy cleanup is unavailable")]
    Unavailable,
    #[error("stored account policy cleanup state is invalid")]
    CorruptStoredState,
}

/// Time-based security-audit cleanup. Does not expire consent evidence.
#[derive(Clone)]
pub struct CleanupRetention {
    retention: Arc<dyn PolicyRetentionRepository>,
    clock: Arc<dyn ServerClock + Send + Sync>,
    security_audit_retention_micros: i64,
}

impl CleanupRetention {
    pub fn new(
        retention: Arc<dyn PolicyRetentionRepository>,
        clock: Arc<dyn ServerClock + Send + Sync>,
        security_audit_retention_micros: i64,
    ) -> Result<Self, CleanupRetentionError> {
        if security_audit_retention_micros <= 0 {
            return Err(CleanupRetentionError::InvalidRetentionHorizon);
        }
        Ok(Self {
            retention,
            clock,
            security_audit_retention_micros,
        })
    }

    /// Expire one bounded security-audit batch using server time.
    ///
    /// Evidence is never selected. Empty batches are success. Persistence failure fails
    /// closed without claiming the batch succeeded.
    pub async fn cleanup(
        &self,
        command: CleanupRetentionCommand,
    ) -> Result<PolicyCleanupOutcome, CleanupRetentionError> {
        if command.batch_limit() == 0 {
            return Err(CleanupRetentionError::InvalidBatchLimit);
        }
        let now = self.clock.now();
        let audit_cutoff = self.audit_cutoff(now)?;
        let audits = self
            .retention
            .expire_security_audits(audit_cutoff, command.batch_limit())
            .await
            .map_err(map_retention_error)?;
        Ok(PolicyCleanupOutcome { audits })
    }

    fn audit_cutoff(&self, now: ServerInstant) -> Result<ServerInstant, CleanupRetentionError> {
        now.as_unix_micros()
            .checked_sub(self.security_audit_retention_micros)
            .map(ServerInstant::from_unix_micros)
            .ok_or(CleanupRetentionError::Unavailable)
    }
}

impl fmt::Debug for CleanupRetention {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CleanupRetention")
            .field("retention", &"PolicyRetentionRepository(REDACTED)")
            .field("clock", &"ServerClock(REDACTED)")
            .field(
                "security_audit_retention_micros",
                &self.security_audit_retention_micros,
            )
            .finish()
    }
}

fn principal_key_is_bounded(key: &str) -> bool {
    let Some(digest) = key.strip_prefix(PRINCIPAL_KEY_PREFIX) else {
        return false;
    };
    digest.len() == PRINCIPAL_DIGEST_HEX_LEN
        && digest
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn map_owner_error(error: PolicyRightsRepositoryError) -> PolicyError {
    match error {
        PolicyRightsRepositoryError::Unavailable
        | PolicyRightsRepositoryError::CorruptStoredState
        | PolicyRightsRepositoryError::InvalidBatchLimit => PolicyError::Unavailable,
    }
}

fn map_retention_error(error: PolicyRightsRepositoryError) -> CleanupRetentionError {
    match error {
        PolicyRightsRepositoryError::Unavailable => CleanupRetentionError::Unavailable,
        PolicyRightsRepositoryError::CorruptStoredState => {
            CleanupRetentionError::CorruptStoredState
        }
        PolicyRightsRepositoryError::InvalidBatchLimit => CleanupRetentionError::InvalidBatchLimit,
    }
}

fn sanitize_export(value: Value) -> Result<Value, PolicyError> {
    let Value::Object(mut map) = value else {
        return Err(PolicyError::Unavailable);
    };
    let evidence = take_array(&mut map, "evidence")?;
    let entitlements = take_array(&mut map, "entitlements")?;
    let decisions = take_array(&mut map, "decisions")?;
    if !map.is_empty() {
        return Err(PolicyError::Unavailable);
    }
    Ok(Value::Object(Map::from_iter([
        ("evidence".to_owned(), evidence),
        ("entitlements".to_owned(), entitlements),
        ("decisions".to_owned(), decisions),
    ])))
}

fn take_array(map: &mut Map<String, Value>, field: &str) -> Result<Value, PolicyError> {
    let mut value = map.remove(field).unwrap_or(Value::Array(Vec::new()));
    let Value::Array(items) = &mut value else {
        return Err(PolicyError::Unavailable);
    };
    for item in items.iter_mut() {
        if !item.is_object() {
            return Err(PolicyError::Unavailable);
        }
        strip_forbidden(item);
    }
    Ok(value)
}

fn strip_forbidden(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for field in FORBIDDEN_EXPORT_FIELDS {
                map.remove(*field);
            }
            for nested in map.values_mut() {
                strip_forbidden(nested);
            }
        }
        Value::Array(items) => {
            for item in items {
                strip_forbidden(item);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use serde_json::json;

    use super::*;

    const OWNER_KEY: &str = "ap1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const OTHER_KEY: &str = "ap1:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";
    const SECRET: &str = "hmac-secret-bytes";
    const NOW_MICROS: i64 = 400 * 24 * 60 * 60 * 1_000_000;

    #[derive(Clone)]
    struct FixedClock(ServerInstant);

    impl ServerClock for FixedClock {
        fn now(&self) -> ServerInstant {
            self.0
        }
    }

    struct FakeOwners {
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<String>>>,
        export: Result<Value, PolicyRightsRepositoryError>,
        erased: Result<u64, PolicyRightsRepositoryError>,
    }

    #[async_trait]
    impl PolicyOwnerRightsRepository for FakeOwners {
        async fn load_owned_export(
            &self,
            principal_key: &str,
        ) -> Result<Value, PolicyRightsRepositoryError> {
            self.calls.lock().expect("calls lock").push("export");
            self.seen
                .lock()
                .expect("seen lock")
                .push(principal_key.to_owned());
            self.export.clone()
        }

        async fn erase_owned(
            &self,
            principal_key: &str,
        ) -> Result<u64, PolicyRightsRepositoryError> {
            self.calls.lock().expect("calls lock").push("erase");
            self.seen
                .lock()
                .expect("seen lock")
                .push(principal_key.to_owned());
            self.erased
        }
    }

    struct FakeRetention {
        calls: Arc<Mutex<Vec<&'static str>>>,
        args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
        audits: Result<RetentionBatchOutcome, PolicyRightsRepositoryError>,
    }

    #[async_trait]
    impl PolicyRetentionRepository for FakeRetention {
        async fn expire_security_audits(
            &self,
            occurred_at_cutoff: ServerInstant,
            batch_limit: u32,
        ) -> Result<RetentionBatchOutcome, PolicyRightsRepositoryError> {
            self.calls.lock().expect("calls lock").push("audits");
            self.args
                .lock()
                .expect("args lock")
                .push((occurred_at_cutoff, batch_limit));
            self.audits
        }
    }

    struct OwnerHarness {
        service: PolicyDataRights,
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<String>>>,
    }

    struct RetentionHarness {
        service: CleanupRetention,
        calls: Arc<Mutex<Vec<&'static str>>>,
        args: Arc<Mutex<Vec<(ServerInstant, u32)>>>,
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory rights future unexpectedly pending"),
        }
    }

    fn owners(
        export: Result<Value, PolicyRightsRepositoryError>,
        erased: Result<u64, PolicyRightsRepositoryError>,
    ) -> OwnerHarness {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let service = PolicyDataRights::new(Arc::new(FakeOwners {
            calls: Arc::clone(&calls),
            seen: Arc::clone(&seen),
            export,
            erased,
        }));
        OwnerHarness {
            service,
            calls,
            seen,
        }
    }

    fn retention(
        audits: Result<RetentionBatchOutcome, PolicyRightsRepositoryError>,
        horizon: i64,
        now: i64,
    ) -> Result<RetentionHarness, CleanupRetentionError> {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let args = Arc::new(Mutex::new(Vec::new()));
        let service = CleanupRetention::new(
            Arc::new(FakeRetention {
                calls: Arc::clone(&calls),
                args: Arc::clone(&args),
                audits,
            }),
            Arc::new(FixedClock(ServerInstant::from_unix_micros(now))),
            horizon,
        )?;
        Ok(RetentionHarness {
            service,
            calls,
            args,
        })
    }

    fn sample_export() -> Value {
        json!({
            "evidence": [{ "kind": "accept", "principal_key": OWNER_KEY, "secret": SECRET }],
            "entitlements": [{ "status": "granted", "operator_id": "admin-1", "reason": "grant" }],
            "decisions": [{ "product_access": "allowed", "hmac": SECRET }],
        })
    }

    #[test]
    fn export_strips_secrets_operator_fields_and_keeps_owner_payload() {
        let harness = owners(Ok(sample_export()), Ok(0));
        let contribution = ready(harness.service.export(OWNER_KEY)).expect("export");
        assert_eq!(
            contribution,
            json!({
                "evidence": [{ "kind": "accept" }],
                "entitlements": [{ "status": "granted" }],
                "decisions": [{ "product_access": "allowed" }],
            })
        );
        assert_eq!(harness.calls.lock().expect("calls").as_slice(), ["export"]);
        assert_eq!(harness.seen.lock().expect("seen").as_slice(), [OWNER_KEY]);
        let rendered = contribution.to_string();
        assert!(!rendered.contains(SECRET));
        assert!(!rendered.contains("operator_id"));
        assert!(!rendered.contains(OTHER_KEY));
    }

    #[test]
    fn owner_export_for_unknown_owner_is_empty_and_non_enumerating() {
        let empty = json!({
            "evidence": [],
            "entitlements": [],
            "decisions": [],
        });
        let harness = owners(Ok(empty.clone()), Ok(0));
        let contribution = ready(harness.service.export(OWNER_KEY)).expect("empty");
        assert_eq!(contribution, empty);
    }

    #[test]
    fn invalid_principal_key_fails_closed_without_calling_the_port() {
        let harness = owners(Ok(sample_export()), Ok(4));
        assert!(matches!(
            ready(harness.service.export("not-a-principal-key")),
            Err(PolicyError::InvalidRequest)
        ));
        assert!(matches!(
            ready(
                harness
                    .service
                    .erase("ap1:NOTLOWERCASEHEXNOTLOWERCASEHEXNOTLOWERCASEHEXNOTLOWERCASE")
            ),
            Err(PolicyError::InvalidRequest)
        ));
        assert!(harness.calls.lock().expect("calls").is_empty());
        assert!(harness.seen.lock().expect("seen").is_empty());
    }

    #[test]
    fn extra_export_fields_fail_closed() {
        let harness = owners(
            Ok(json!({
                "evidence": [],
                "entitlements": [],
                "decisions": [],
                "other_owners": [{ "principal_key": OTHER_KEY }],
            })),
            Ok(0),
        );
        assert!(matches!(
            ready(harness.service.export(OWNER_KEY)),
            Err(PolicyError::Unavailable)
        ));
    }

    #[test]
    fn erase_is_idempotent_for_unknown_and_repeat_owners() {
        let missing = owners(Ok(json!({})), Ok(0));
        assert_eq!(
            ready(missing.service.erase(OWNER_KEY)).expect("unknown"),
            DeletionCleanupOutcome::AlreadyCleaned
        );
        let present = owners(Ok(json!({})), Ok(3));
        assert_eq!(
            ready(present.service.erase(OWNER_KEY)).expect("cleaned"),
            DeletionCleanupOutcome::Cleaned
        );
        assert_eq!(present.calls.lock().expect("calls").as_slice(), ["erase"]);
        assert_eq!(present.seen.lock().expect("seen").as_slice(), [OWNER_KEY]);
    }

    #[test]
    fn cleanup_expires_security_audits_by_configured_horizon_and_never_selects_evidence() {
        let harness = retention(
            Ok(RetentionBatchOutcome::new(4)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            NOW_MICROS,
        )
        .expect("cleanup");
        let outcome =
            ready(harness.service.cleanup(CleanupRetentionCommand::new(25))).expect("batch");
        assert_eq!(outcome.audits().deleted_count(), 4);
        assert_eq!(harness.calls.lock().expect("calls").as_slice(), ["audits"]);
        assert_eq!(
            harness.args.lock().expect("args").as_slice(),
            [(
                ServerInstant::from_unix_micros(
                    NOW_MICROS - DEFAULT_SECURITY_AUDIT_RETENTION_MICROS
                ),
                25
            )]
        );
        let source = include_str!("rights.rs");
        let production = source.split("#[cfg(test)]").next().expect("production");
        assert!(production.contains("expire_security_audits"));
        assert!(!production.contains("expire_evidence"));
        assert!(!production.contains("sqlx"));
        assert!(!production.contains("PgPool"));
    }

    #[test]
    fn zero_horizon_and_zero_batch_fail_closed() {
        assert_eq!(
            retention(Ok(RetentionBatchOutcome::new(1)), 0, NOW_MICROS).err(),
            Some(CleanupRetentionError::InvalidRetentionHorizon)
        );
        let harness = retention(
            Ok(RetentionBatchOutcome::new(1)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            NOW_MICROS,
        )
        .expect("cleanup");
        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(0))),
            Err(CleanupRetentionError::InvalidBatchLimit)
        );
        assert!(harness.calls.lock().expect("calls").is_empty());
    }

    #[test]
    fn audit_cutoff_underflow_fails_closed_without_deleting() {
        let harness = retention(
            Ok(RetentionBatchOutcome::new(1)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            i64::MIN,
        )
        .expect("cleanup");
        assert_eq!(
            ready(harness.service.cleanup(CleanupRetentionCommand::new(1))),
            Err(CleanupRetentionError::Unavailable)
        );
        assert!(harness.calls.lock().expect("calls").is_empty());
        assert!(harness.args.lock().expect("args").is_empty());
    }

    #[test]
    fn debug_redacts_keys_secrets_and_store_identity() {
        let rights = owners(Ok(sample_export()), Ok(0));
        let cleanup = retention(
            Ok(RetentionBatchOutcome::new(1)),
            DEFAULT_SECURITY_AUDIT_RETENTION_MICROS,
            NOW_MICROS,
        )
        .expect("cleanup");
        let rendered = format!(
            "{:?} {:?} {:?}",
            rights.service,
            cleanup.service,
            CleanupRetentionCommand::new(8)
        );
        assert!(rendered.contains("REDACTED"));
        assert!(!rendered.contains(OWNER_KEY));
        assert!(!rendered.contains(SECRET));
        assert!(!rendered.contains("sqlx"));
        assert!(!rendered.contains("postgres://"));
    }
}
