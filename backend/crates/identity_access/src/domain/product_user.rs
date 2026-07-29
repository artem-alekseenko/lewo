//! Internal product user identity and persisted account lifecycle (FR-AUTH-004,
//! FR-AUTH-008, DM-001/DM-002).
//!
//! A `ProductUserId` is product-generated and always distinct from any external
//! identifier (DM-002). The account lifecycle is supplied by the trusted policy producer;
//! `disabled`, `deletion_pending`, and `deleted` always deny data access regardless of the
//! independent access/consent decisions.

use shared_kernel::ProductUserId;

/// Resolved internal product user identity.
///
/// Wraps the opaque product-generated identifier so application code passes a typed
/// identity rather than raw bytes. The identifier is never derived from external claims.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ProductUser {
    id: ProductUserId,
}

impl ProductUser {
    #[must_use]
    pub const fn new(id: ProductUserId) -> Self {
        Self { id }
    }

    #[must_use]
    pub const fn id(self) -> ProductUserId {
        self.id
    }
}

/// Persisted account lifecycle supplied by the trusted policy producer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLifecycle {
    Active,
    Disabled,
    DeletionPending,
    Deleted,
}

impl PolicyLifecycle {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::DeletionPending => "deletion_pending",
            Self::Deleted => "deleted",
        }
    }

    /// Resolve an explicitly allowed lifecycle transition.
    ///
    /// The feature documents no reactivation path. Access-denying states may
    /// only remain unchanged or advance toward deletion; absent transitions
    /// fail closed.
    #[must_use]
    pub const fn transition_to(self, next: Self) -> Option<PolicyLifecycleTransition> {
        match (self, next) {
            (current, proposed) if current as u8 == proposed as u8 => {
                Some(PolicyLifecycleTransition::SupersedingEvidence)
            }
            (Self::Active, Self::Disabled) => Some(PolicyLifecycleTransition::Disable),
            (Self::Active | Self::Disabled, Self::DeletionPending) => {
                Some(PolicyLifecycleTransition::BeginDeletion)
            }
            (Self::Active | Self::Disabled | Self::DeletionPending, Self::Deleted) => {
                Some(PolicyLifecycleTransition::CompleteDeletion)
            }
            _ => None,
        }
    }

    /// Resolve the fail-closed lifecycle authorization for data access (FR-AUTH-008).
    ///
    /// Only `Active` is authorized. `Disabled` denies as disabled; `deletion_pending` and
    /// `deleted` deny as deleted so an in-progress or completed deletion never exposes
    /// data or permits rebinding, while the internal disabled/deleted distinction is
    /// preserved for audit.
    #[must_use]
    pub const fn authorize(self) -> LifecycleAuthorization {
        match self {
            Self::Active => LifecycleAuthorization::Active,
            Self::Disabled => LifecycleAuthorization::Disabled,
            Self::DeletionPending | Self::Deleted => LifecycleAuthorization::Deleted,
        }
    }
}

/// Closed transition vocabulary for persisted account lifecycle evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PolicyLifecycleTransition {
    SupersedingEvidence,
    Disable,
    BeginDeletion,
    CompleteDeletion,
}

/// Fail-closed lifecycle authorization result mapped from the persisted lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LifecycleAuthorization {
    Active,
    Disabled,
    Deleted,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_active_lifecycle_is_authorized() {
        assert_eq!(
            PolicyLifecycle::Active.authorize(),
            LifecycleAuthorization::Active
        );
        assert_eq!(
            PolicyLifecycle::Disabled.authorize(),
            LifecycleAuthorization::Disabled
        );
        assert_eq!(
            PolicyLifecycle::DeletionPending.authorize(),
            LifecycleAuthorization::Deleted
        );
        assert_eq!(
            PolicyLifecycle::Deleted.authorize(),
            LifecycleAuthorization::Deleted
        );
    }
}
