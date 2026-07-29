//! Identity-mapping conflict as an application-safe domain condition (FR-AUTH-008,
//! FM-AUTH-008, DM-001).
//!
//! A mapping conflict is a persistent database state in which one exact policy principal
//! cannot resolve to a single authoritative product user. It is security sensitive: the
//! condition carries only a bounded, redaction-safe classification and never the competing
//! `ProductUser` identifiers, issuer, external subject, or any mapping row. The public
//! outcome is always the stable `account_access_unavailable`, and an unchanged automatic
//! retry does not resolve it.

/// Bounded classification of why a mapping could not resolve to one authoritative user.
///
/// Every variant is safe for diagnostics: it distinguishes the internal condition for
/// operators without revealing which identities or product users were involved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MappingConflictKind {
    /// More than one mapping resolves for the exact locked policy principal.
    AmbiguousMapping,
    /// A committed mapping is inconsistent with the locked policy principal.
    UnresolvableWinner,
    /// Stored mapping state is structurally invalid.
    CorruptState,
}

impl MappingConflictKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::AmbiguousMapping => "ambiguous_mapping",
            Self::UnresolvableWinner => "unresolvable_winner",
            Self::CorruptState => "corrupt_state",
        }
    }
}

/// A detected identity-mapping conflict.
///
/// Holds only a bounded classification. Construction requires no identity material, so a
/// conflict value cannot carry a subject, issuer, or competing product-user identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MappingConflict {
    kind: MappingConflictKind,
}

impl MappingConflict {
    #[must_use]
    pub const fn new(kind: MappingConflictKind) -> Self {
        Self { kind }
    }

    #[must_use]
    pub const fn kind(self) -> MappingConflictKind {
        self.kind
    }
}
