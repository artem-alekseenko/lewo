//! Lifecycle authorization use case (FR-AUTH-008, FM-AUTH-006, FM-AUTH-007).
//!
//! Only an `active` account is authorized for data access. A `disabled` account is denied
//! as [`account_disabled`] and a `deletion_pending`/`deleted` account as [`account_deleted`],
//! preserving the internal distinction while never exposing lifecycle metadata in the
//! public error. Every denial is recorded through the shared [`IdentityAuditPolicy`]. This
//! use case never mutates lifecycle state and never recreates, remaps, or resurrects a
//! deleted user.
//!
//! [`account_disabled`]: AuthorizeActiveUserError::Disabled
//! [`account_deleted`]: AuthorizeActiveUserError::Deleted

use shared_kernel::ProductUserId;
use thiserror::Error;

use super::audit_policy::IdentityAuditPolicy;
use super::ports::identity_audit::{AppendIdentityAuditRecord, IdentityAuditCorrelationId};
use crate::domain::product_user::{LifecycleAuthorization, PolicyLifecycle};

/// Fail-closed lifecycle authorization outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum AuthorizeActiveUserError {
    /// Account is disabled; maps to the public `account_disabled`.
    #[error("account is disabled")]
    Disabled,
    /// Account is deleted or pending deletion; maps to the public `account_deleted`.
    #[error("account is deleted")]
    Deleted,
    /// The mandatory lifecycle-denial audit could not be recorded; fail closed.
    #[error("audit persistence is unavailable")]
    AuditPersistenceUnavailable,
}

/// Planned lifecycle authorization for transactional or standalone persistence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleAuthorizationPlan {
    Allowed,
    Denied {
        error: AuthorizeActiveUserError,
        audit: AppendIdentityAuditRecord,
    },
}

/// Authorizes only active accounts and audits every lifecycle denial.
#[derive(Clone)]
pub struct AuthorizeActiveUser {
    audit_policy: IdentityAuditPolicy,
}

impl AuthorizeActiveUser {
    #[must_use]
    pub fn new(audit_policy: IdentityAuditPolicy) -> Self {
        Self { audit_policy }
    }

    /// Decide lifecycle authorization and build the bounded denial audit when required.
    ///
    /// This is the single authoritative lifecycle decision implementation shared by
    /// standalone authorization and transactional identity resolution.
    pub fn plan_lifecycle_authorization(
        &self,
        lifecycle: PolicyLifecycle,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<LifecycleAuthorizationPlan, AuthorizeActiveUserError> {
        let authorization = lifecycle.authorize();
        match authorization {
            LifecycleAuthorization::Active => Ok(LifecycleAuthorizationPlan::Allowed),
            LifecycleAuthorization::Disabled | LifecycleAuthorization::Deleted => {
                let audit = self
                    .audit_policy
                    .build_lifecycle_denial_record(
                        lifecycle,
                        authorization,
                        product_user_id,
                        correlation_id,
                    )
                    .map_err(|_| AuthorizeActiveUserError::AuditPersistenceUnavailable)?;
                let error = match authorization {
                    LifecycleAuthorization::Disabled => AuthorizeActiveUserError::Disabled,
                    LifecycleAuthorization::Active => unreachable!("handled above"),
                    LifecycleAuthorization::Deleted => AuthorizeActiveUserError::Deleted,
                };
                Ok(LifecycleAuthorizationPlan::Denied { error, audit })
            }
        }
    }

    /// Authorize a persisted lifecycle for data access.
    ///
    /// `product_user_id` is included in the denial audit for correlation when the resolved
    /// user is known; it is never required and is omitted before mapping resolution.
    pub async fn authorize(
        &self,
        lifecycle: PolicyLifecycle,
        product_user_id: Option<ProductUserId>,
        correlation_id: Option<IdentityAuditCorrelationId>,
    ) -> Result<(), AuthorizeActiveUserError> {
        match self.plan_lifecycle_authorization(lifecycle, product_user_id, correlation_id)? {
            LifecycleAuthorizationPlan::Allowed => Ok(()),
            LifecycleAuthorizationPlan::Denied { error, audit } => {
                self.audit_policy
                    .append_record(audit)
                    .await
                    .map_err(|_| AuthorizeActiveUserError::AuditPersistenceUnavailable)?;
                Err(error)
            }
        }
    }
}
