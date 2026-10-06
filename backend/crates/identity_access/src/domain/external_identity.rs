//! Canonical external-identity value objects (FR-AUTH-004, DM-002).
//!
//! The exact verified issuer/subject pair is the mapping identity. These domain value
//! objects carry no persistence, HTTP, or provider-SDK concerns and never format their raw
//! values, so diagnostics cannot leak a subject (FR-SEC-005). Verified construction stays
//! `pub(crate)`: production callers obtain an `ExternalIdentity` only from a fully verified
//! external principal.

use std::fmt;

use thiserror::Error;

/// Bound shared with the accepted identity persistence schema.
pub const MAX_EXTERNAL_ISSUER_CHARS: usize = 512;
/// Firebase UID bound selected by ADR-0004.
pub const MAX_EXTERNAL_SUBJECT_CHARS: usize = 128;

/// Exact verified external issuer.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalIssuer(Box<str>);

impl ExternalIssuer {
    pub(crate) fn from_verified(value: String) -> Result<Self, ExternalIdentityValueError> {
        validate_identity_value(&value, MAX_EXTERNAL_ISSUER_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    /// Exact provider value; callers must not normalize it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExternalIssuer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExternalIssuer(VERIFIED_REDACTED)")
    }
}

/// Exact verified external subject.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalSubject(Box<str>);

impl ExternalSubject {
    pub(crate) fn from_verified(value: String) -> Result<Self, ExternalIdentityValueError> {
        validate_identity_value(&value, MAX_EXTERNAL_SUBJECT_CHARS)?;
        Ok(Self(value.into_boxed_str()))
    }

    /// Exact provider value for the mapping boundary; never log this value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ExternalSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ExternalSubject(VERIFIED_REDACTED)")
    }
}

fn validate_identity_value(
    value: &str,
    max_chars: usize,
) -> Result<(), ExternalIdentityValueError> {
    if value.is_empty() {
        return Err(ExternalIdentityValueError::Empty);
    }
    if value.chars().count() > max_chars {
        return Err(ExternalIdentityValueError::TooLong);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub(crate) enum ExternalIdentityValueError {
    #[error("verified identity value is empty")]
    Empty,
    #[error("verified identity value exceeds its accepted bound")]
    TooLong,
}

/// Canonical mapping identity: the exact issuer-subject pair (FR-AUTH-004).
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ExternalIdentity {
    issuer: ExternalIssuer,
    subject: ExternalSubject,
}

impl ExternalIdentity {
    pub(crate) fn from_verified(
        issuer: String,
        subject: String,
    ) -> Result<Self, ExternalIdentityValueError> {
        Ok(Self {
            issuer: ExternalIssuer::from_verified(issuer)?,
            subject: ExternalSubject::from_verified(subject)?,
        })
    }

    /// Construct a bounded synthetic identity for non-production tests.
    ///
    /// Production callers must obtain this value from a verified external principal.
    #[cfg(any(
        feature = "firebase-test-support",
        feature = "nonproduction-fixture-support"
    ))]
    pub fn synthetic_for_tests(
        issuer: String,
        subject: String,
    ) -> Result<Self, SyntheticExternalIdentityError> {
        Self::from_verified(issuer, subject).map_err(|_| SyntheticExternalIdentityError)
    }

    #[must_use]
    pub fn issuer(&self) -> &ExternalIssuer {
        &self.issuer
    }

    #[must_use]
    pub fn subject(&self) -> &ExternalSubject {
        &self.subject
    }
}

/// Invalid synthetic external identity used by the non-production test seam.
#[cfg(any(
    feature = "firebase-test-support",
    feature = "nonproduction-fixture-support"
))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("synthetic external identity is invalid")]
pub struct SyntheticExternalIdentityError;

impl fmt::Debug for ExternalIdentity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalIdentity")
            .field("issuer", &"VERIFIED_REDACTED")
            .field("subject", &"VERIFIED_REDACTED")
            .finish()
    }
}
