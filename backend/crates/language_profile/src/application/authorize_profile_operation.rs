//! Profile-operation authorization use case (FR-OFF-002, FR-OFF-004, ADR-0007).
//!
//! The authenticated [`ProductUserId`] is the only owner authority accepted here. The
//! caller supplies no `AccountBindingId`: the head repository creates or reads the stable
//! server-issued binding, and the operation repository copies it from the authoritative
//! locked head while persisting the operation context. The use case fails closed if the
//! two repository observations disagree and never includes the binding in audit details.

use std::fmt;
use std::sync::Arc;

use async_trait::async_trait;
use shared_kernel::{AccountBindingId, ProductUserId, ServerInstant};
use thiserror::Error;

use super::audit_policy::{ProfileAuditPolicy, ProfileOperationAuthorization};
use super::ports::profile_audit::{
    ProfileAuditCorrelationId, ProfileAuditError, ProfileAuditOperationId,
};

macro_rules! opaque_uuid_identifier {
    ($(#[$metadata:meta])* $name:ident, $debug_name:literal) => {
        $(#[$metadata])*
        #[derive(Clone, Copy, PartialEq, Eq)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Construct from the validated UUID bytes supplied by the owning boundary.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Return the opaque UUID bytes for an application-port call.
            #[must_use]
            pub const fn as_bytes(self) -> [u8; 16] {
                self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(concat!($debug_name, "(REDACTED)"))
            }
        }
    };
}

opaque_uuid_identifier!(
    /// Stable client-generated identifier for one logical profile mutation.
    ProfileOperationId,
    "ProfileOperationId"
);
opaque_uuid_identifier!(
    /// Server-owned onboarding session identifier copied into authorization state.
    OnboardingSessionId,
    "OnboardingSessionId"
);
opaque_uuid_identifier!(
    /// Server-owned screen-document identifier copied into authorization state.
    ScreenDocumentId,
    "ScreenDocumentId"
);
opaque_uuid_identifier!(
    /// Correlation identifier copied into authorization state and bounded audit facts.
    ProfileCorrelationId,
    "ProfileCorrelationId"
);

/// Owner and cross-module context required to authorize one profile operation.
///
/// `AccountBindingId` is deliberately absent. An adapter must obtain it from the
/// authoritative profile head rather than from this command or another caller value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AuthorizeProfileOperationCommand {
    product_user_id: ProductUserId,
    operation_id: ProfileOperationId,
    onboarding_session_id: OnboardingSessionId,
    document_id: ScreenDocumentId,
    correlation_id: ProfileCorrelationId,
}

impl AuthorizeProfileOperationCommand {
    #[must_use]
    pub const fn new(
        product_user_id: ProductUserId,
        operation_id: ProfileOperationId,
        onboarding_session_id: OnboardingSessionId,
        document_id: ScreenDocumentId,
        correlation_id: ProfileCorrelationId,
    ) -> Self {
        Self {
            product_user_id,
            operation_id,
            onboarding_session_id,
            document_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn product_user_id(self) -> ProductUserId {
        self.product_user_id
    }

    #[must_use]
    pub const fn operation_id(self) -> ProfileOperationId {
        self.operation_id
    }

    #[must_use]
    pub const fn onboarding_session_id(self) -> OnboardingSessionId {
        self.onboarding_session_id
    }

    #[must_use]
    pub const fn document_id(self) -> ScreenDocumentId {
        self.document_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> ProfileCorrelationId {
        self.correlation_id
    }
}

impl fmt::Debug for AuthorizeProfileOperationCommand {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthorizeProfileOperationCommand")
            .field("authorization_context", &"REDACTED")
            .finish()
    }
}

/// Stable binding observed after idempotently creating or reading the profile head.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct ProfileHeadBinding {
    account_binding_id: AccountBindingId,
}

impl ProfileHeadBinding {
    #[must_use]
    pub const fn new(account_binding_id: AccountBindingId) -> Self {
        Self { account_binding_id }
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }
}

impl fmt::Debug for ProfileHeadBinding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProfileHeadBinding")
            .field("account_binding_id", &"REDACTED")
            .finish()
    }
}

/// Bounded failures from profile-head initialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileHeadRepositoryError {
    #[error("profile head repository is unavailable")]
    Unavailable,
    #[error("profile head initialization conflicted")]
    Conflict,
    #[error("profile head state is invalid")]
    CorruptStoredState,
}

/// Application-owned port for stable profile-head binding initialization.
#[async_trait]
pub trait ProfileHeadRepository: Send + Sync {
    /// Return the existing head binding or create one independently generated UUIDv4.
    async fn create_or_read_binding(
        &self,
        product_user_id: ProductUserId,
    ) -> Result<ProfileHeadBinding, ProfileHeadRepositoryError>;
}

/// Whether operation persistence created a row or reused the exact existing row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileOperationAuthorizationStatus {
    Created,
    Existing,
}

/// Authoritative operation metadata returned after persistence.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PersistedProfileOperationAuthorization {
    status: ProfileOperationAuthorizationStatus,
    account_binding_id: AccountBindingId,
    expires_at: ServerInstant,
}

impl PersistedProfileOperationAuthorization {
    #[must_use]
    pub const fn new(
        status: ProfileOperationAuthorizationStatus,
        account_binding_id: AccountBindingId,
        expires_at: ServerInstant,
    ) -> Self {
        Self {
            status,
            account_binding_id,
            expires_at,
        }
    }

    #[must_use]
    pub const fn status(self) -> ProfileOperationAuthorizationStatus {
        self.status
    }

    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn expires_at(self) -> ServerInstant {
        self.expires_at
    }
}

impl fmt::Debug for PersistedProfileOperationAuthorization {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PersistedProfileOperationAuthorization")
            .field("status", &self.status)
            .field("account_binding_id", &"REDACTED")
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

/// Bounded operation-persistence failures without owner or binding details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ProfileOperationAuthorizationRepositoryError {
    #[error("profile operation repository is unavailable")]
    Unavailable,
    #[error("profile operation was not found")]
    NotFound,
    #[error("profile operation authorization conflicts with existing state")]
    Conflict,
    #[error("profile operation state is invalid")]
    CorruptStoredState,
}

/// Application-owned port for operation authorization persistence.
///
/// Implementations must copy `AccountBindingId` from the locked authoritative head and
/// persist the command's owner, operation, session, document, and correlation values.
/// They must not accept a client binding through another channel.
#[async_trait]
pub trait ProfileOperationAuthorizationRepository: Send + Sync {
    async fn authorize_operation(
        &self,
        command: &AuthorizeProfileOperationCommand,
    ) -> Result<PersistedProfileOperationAuthorization, ProfileOperationAuthorizationRepositoryError>;
}

/// Public application result used while assembling an issued screen document.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct AuthorizedProfileOperation {
    account_binding_id: AccountBindingId,
    operation_expires_at: ServerInstant,
}

impl AuthorizedProfileOperation {
    #[must_use]
    pub const fn account_binding_id(self) -> AccountBindingId {
        self.account_binding_id
    }

    #[must_use]
    pub const fn operation_expires_at(self) -> ServerInstant {
        self.operation_expires_at
    }
}

impl fmt::Debug for AuthorizedProfileOperation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AuthorizedProfileOperation")
            .field("account_binding_id", &"REDACTED")
            .field("operation_expires_at", &self.operation_expires_at)
            .finish()
    }
}

/// Fail-closed application errors mapped by the outer composition layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AuthorizeProfileOperationError {
    #[error("profile authorization is unavailable")]
    Unavailable,
    #[error("profile operation was not found")]
    ResourceNotFound,
    #[error("profile operation identifier was reused")]
    OperationIdentifierReused,
    #[error("account access is unavailable")]
    AccountAccessUnavailable,
    #[error("profile authorization audit is unavailable")]
    AuditPersistenceUnavailable,
}

/// Creates or reuses the stable profile binding and preauthorizes one mutation.
#[derive(Clone)]
pub struct AuthorizeProfileOperation {
    profile_heads: Arc<dyn ProfileHeadRepository>,
    operations: Arc<dyn ProfileOperationAuthorizationRepository>,
    audit_policy: ProfileAuditPolicy,
}

impl AuthorizeProfileOperation {
    #[must_use]
    pub fn new(
        profile_heads: Arc<dyn ProfileHeadRepository>,
        operations: Arc<dyn ProfileOperationAuthorizationRepository>,
        audit_policy: ProfileAuditPolicy,
    ) -> Self {
        Self {
            profile_heads,
            operations,
            audit_policy,
        }
    }

    /// Authorize an operation from authenticated owner context.
    ///
    /// The success audit is mandatory. If its append fails, this call fails closed; an
    /// exact retry can recover the already-persisted authorization and audit it as an
    /// existing operation.
    pub async fn authorize(
        &self,
        command: AuthorizeProfileOperationCommand,
    ) -> Result<AuthorizedProfileOperation, AuthorizeProfileOperationError> {
        let head = self
            .profile_heads
            .create_or_read_binding(command.product_user_id())
            .await
            .map_err(map_head_error)?;
        let operation = self
            .operations
            .authorize_operation(&command)
            .await
            .map_err(map_operation_error)?;

        if head.account_binding_id() != operation.account_binding_id() {
            return Err(AuthorizeProfileOperationError::AccountAccessUnavailable);
        }

        let audit_outcome = match operation.status() {
            ProfileOperationAuthorizationStatus::Created => ProfileOperationAuthorization::Created,
            ProfileOperationAuthorizationStatus::Existing => {
                ProfileOperationAuthorization::Existing
            }
        };
        self.audit_policy
            .record_operation_authorized(
                audit_outcome,
                command.product_user_id(),
                ProfileAuditOperationId::from_bytes(command.operation_id().as_bytes()),
                Some(ProfileAuditCorrelationId::from_bytes(
                    command.correlation_id().as_bytes(),
                )),
            )
            .await
            .map_err(map_audit_error)?;

        Ok(AuthorizedProfileOperation {
            account_binding_id: operation.account_binding_id(),
            operation_expires_at: operation.expires_at(),
        })
    }
}

fn map_head_error(error: ProfileHeadRepositoryError) -> AuthorizeProfileOperationError {
    match error {
        ProfileHeadRepositoryError::Unavailable => AuthorizeProfileOperationError::Unavailable,
        ProfileHeadRepositoryError::Conflict | ProfileHeadRepositoryError::CorruptStoredState => {
            AuthorizeProfileOperationError::AccountAccessUnavailable
        }
    }
}

fn map_operation_error(
    error: ProfileOperationAuthorizationRepositoryError,
) -> AuthorizeProfileOperationError {
    match error {
        ProfileOperationAuthorizationRepositoryError::Unavailable => {
            AuthorizeProfileOperationError::Unavailable
        }
        ProfileOperationAuthorizationRepositoryError::NotFound => {
            AuthorizeProfileOperationError::ResourceNotFound
        }
        ProfileOperationAuthorizationRepositoryError::Conflict => {
            AuthorizeProfileOperationError::OperationIdentifierReused
        }
        ProfileOperationAuthorizationRepositoryError::CorruptStoredState => {
            AuthorizeProfileOperationError::AccountAccessUnavailable
        }
    }
}

fn map_audit_error(error: ProfileAuditError) -> AuthorizeProfileOperationError {
    match error {
        ProfileAuditError::Unavailable => {
            AuthorizeProfileOperationError::AuditPersistenceUnavailable
        }
        ProfileAuditError::InvalidRecord => {
            AuthorizeProfileOperationError::AccountAccessUnavailable
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::Mutex;
    use std::task::{Context, Poll, Waker};

    use super::super::ports::profile_audit::{
        AppendProfileAuditRecord, ProfileAudit, ProfileAuditAppended,
    };
    use super::*;

    #[derive(Clone)]
    struct FakeProfileHeads {
        calls: Arc<Mutex<Vec<&'static str>>>,
        result: Result<ProfileHeadBinding, ProfileHeadRepositoryError>,
    }

    #[async_trait]
    impl ProfileHeadRepository for FakeProfileHeads {
        async fn create_or_read_binding(
            &self,
            _product_user_id: ProductUserId,
        ) -> Result<ProfileHeadBinding, ProfileHeadRepositoryError> {
            self.calls.lock().expect("calls lock").push("head");
            self.result
        }
    }

    #[derive(Clone)]
    struct FakeOperations {
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<AuthorizeProfileOperationCommand>>>,
        result: Result<
            PersistedProfileOperationAuthorization,
            ProfileOperationAuthorizationRepositoryError,
        >,
    }

    #[async_trait]
    impl ProfileOperationAuthorizationRepository for FakeOperations {
        async fn authorize_operation(
            &self,
            command: &AuthorizeProfileOperationCommand,
        ) -> Result<
            PersistedProfileOperationAuthorization,
            ProfileOperationAuthorizationRepositoryError,
        > {
            self.calls.lock().expect("calls lock").push("operation");
            self.seen.lock().expect("seen lock").push(*command);
            self.result
        }
    }

    struct RecordingAudit {
        calls: Arc<Mutex<Vec<&'static str>>>,
        records: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
        result: Result<ProfileAuditAppended, ProfileAuditError>,
    }

    #[async_trait]
    impl ProfileAudit for RecordingAudit {
        async fn append(
            &self,
            record: AppendProfileAuditRecord,
        ) -> Result<ProfileAuditAppended, ProfileAuditError> {
            self.calls.lock().expect("calls lock").push("audit");
            self.records.lock().expect("records lock").push(record);
            self.result
        }
    }

    struct Harness {
        service: AuthorizeProfileOperation,
        calls: Arc<Mutex<Vec<&'static str>>>,
        seen: Arc<Mutex<Vec<AuthorizeProfileOperationCommand>>>,
        audits: Arc<Mutex<Vec<AppendProfileAuditRecord>>>,
    }

    fn uuid_bytes(seed: u8) -> [u8; 16] {
        let mut bytes = [seed; 16];
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        bytes
    }

    fn binding(seed: u8) -> AccountBindingId {
        AccountBindingId::try_from_persisted_uuid_bytes(uuid_bytes(seed))
            .expect("synthetic binding")
    }

    fn command() -> AuthorizeProfileOperationCommand {
        AuthorizeProfileOperationCommand::new(
            ProductUserId::from_bytes(uuid_bytes(0x11)),
            ProfileOperationId::from_bytes(uuid_bytes(0x21)),
            OnboardingSessionId::from_bytes(uuid_bytes(0x31)),
            ScreenDocumentId::from_bytes(uuid_bytes(0x41)),
            ProfileCorrelationId::from_bytes(uuid_bytes(0x51)),
        )
    }

    fn harness(
        head_result: Result<ProfileHeadBinding, ProfileHeadRepositoryError>,
        operation_result: Result<
            PersistedProfileOperationAuthorization,
            ProfileOperationAuthorizationRepositoryError,
        >,
        audit_result: Result<ProfileAuditAppended, ProfileAuditError>,
    ) -> Harness {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let audits = Arc::new(Mutex::new(Vec::new()));
        let heads = Arc::new(FakeProfileHeads {
            calls: Arc::clone(&calls),
            result: head_result,
        });
        let operations = Arc::new(FakeOperations {
            calls: Arc::clone(&calls),
            seen: Arc::clone(&seen),
            result: operation_result,
        });
        let audit = Arc::new(RecordingAudit {
            calls: Arc::clone(&calls),
            records: Arc::clone(&audits),
            result: audit_result,
        });
        let policy = ProfileAuditPolicy::new(audit, "profile-audit-v1").expect("audit policy");
        Harness {
            service: AuthorizeProfileOperation::new(heads, operations, policy),
            calls,
            seen,
            audits,
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let mut future = std::pin::pin!(future);
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("in-memory authorization future unexpectedly pending"),
        }
    }

    #[test]
    fn authorization_initializes_head_persists_context_audits_and_returns_binding() {
        let account_binding_id = binding(0x61);
        let expires_at = ServerInstant::from_unix_micros(7_000_000);
        let harness = harness(
            Ok(ProfileHeadBinding::new(account_binding_id)),
            Ok(PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Created,
                account_binding_id,
                expires_at,
            )),
            Ok(ProfileAuditAppended),
        );
        let request = command();

        let result = ready(harness.service.authorize(request)).expect("authorization");

        assert_eq!(result.account_binding_id(), account_binding_id);
        assert_eq!(result.operation_expires_at(), expires_at);
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["head", "operation", "audit"]
        );
        assert_eq!(
            harness.seen.lock().expect("seen lock").as_slice(),
            [request]
        );
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits.len(), 1);
        assert_eq!(audits[0].category.as_str(), "operation_authorization");
        assert_eq!(audits[0].outcome.as_str(), "created");
        assert_eq!(audits[0].product_user_id, Some(request.product_user_id()));
        assert_eq!(
            audits[0].operation_id.expect("operation audit").as_bytes(),
            request.operation_id().as_bytes()
        );
        assert_eq!(
            audits[0]
                .correlation_id
                .expect("correlation audit")
                .as_bytes(),
            request.correlation_id().as_bytes()
        );
        assert!(audits[0].details.iter().all(|detail| {
            detail.value().as_str() != account_binding_id.to_canonical_uuid_text()
        }));
    }

    #[test]
    fn exact_retry_records_existing_authorization_without_rotating_binding_or_expiry() {
        let account_binding_id = binding(0x62);
        let expires_at = ServerInstant::from_unix_micros(8_000_000);
        let harness = harness(
            Ok(ProfileHeadBinding::new(account_binding_id)),
            Ok(PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Existing,
                account_binding_id,
                expires_at,
            )),
            Ok(ProfileAuditAppended),
        );

        let result = ready(harness.service.authorize(command())).expect("exact retry");

        assert_eq!(result.account_binding_id(), account_binding_id);
        assert_eq!(result.operation_expires_at(), expires_at);
        let audits = harness.audits.lock().expect("audits lock");
        assert_eq!(audits[0].outcome.as_str(), "existing");
        assert_eq!(audits[0].reason.as_str(), "operation_already_authorized");
    }

    #[test]
    fn binding_mismatch_fails_closed_and_is_never_audited_as_authorized() {
        let harness = harness(
            Ok(ProfileHeadBinding::new(binding(0x63))),
            Ok(PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Existing,
                binding(0x64),
                ServerInstant::from_unix_micros(9_000_000),
            )),
            Ok(ProfileAuditAppended),
        );

        assert_eq!(
            ready(harness.service.authorize(command())),
            Err(AuthorizeProfileOperationError::AccountAccessUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["head", "operation"]
        );
        assert!(harness.audits.lock().expect("audits lock").is_empty());
    }

    #[test]
    fn wrong_owner_and_changed_context_fail_without_authorization_audit() {
        for (repository_error, expected) in [
            (
                ProfileOperationAuthorizationRepositoryError::NotFound,
                AuthorizeProfileOperationError::ResourceNotFound,
            ),
            (
                ProfileOperationAuthorizationRepositoryError::Conflict,
                AuthorizeProfileOperationError::OperationIdentifierReused,
            ),
        ] {
            let harness = harness(
                Ok(ProfileHeadBinding::new(binding(0x65))),
                Err(repository_error),
                Ok(ProfileAuditAppended),
            );
            assert_eq!(ready(harness.service.authorize(command())), Err(expected));
            assert!(harness.audits.lock().expect("audits lock").is_empty());
        }
    }

    #[test]
    fn mandatory_audit_failure_fails_closed_after_persistence() {
        let account_binding_id = binding(0x66);
        let harness = harness(
            Ok(ProfileHeadBinding::new(account_binding_id)),
            Ok(PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Created,
                account_binding_id,
                ServerInstant::from_unix_micros(10_000_000),
            )),
            Err(ProfileAuditError::Unavailable),
        );

        assert_eq!(
            ready(harness.service.authorize(command())),
            Err(AuthorizeProfileOperationError::AuditPersistenceUnavailable)
        );
        assert_eq!(
            harness.calls.lock().expect("calls lock").as_slice(),
            ["head", "operation", "audit"]
        );
    }

    #[test]
    fn sensitive_identifiers_remain_redacted_from_debug_surfaces() {
        let account_binding_id = binding(0x67);
        let rendered = format!(
            "{:?} {:?} {:?}",
            command(),
            ProfileHeadBinding::new(account_binding_id),
            PersistedProfileOperationAuthorization::new(
                ProfileOperationAuthorizationStatus::Created,
                account_binding_id,
                ServerInstant::from_unix_micros(11_000_000),
            )
        );
        assert!(!rendered.contains(&account_binding_id.to_canonical_uuid_text()));
        assert!(!rendered.contains("67676767"));
        assert!(rendered.contains("REDACTED"));
    }
}
