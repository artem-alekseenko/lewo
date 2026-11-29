//! Minimal shared kernel: product-generated identifiers and server-time primitives.

use std::fmt;

use rand::TryRng;
use rand::rngs::SysRng;

/// Opaque product-generated user identifier.
///
/// Wire and persistence use a product UUID; domain code treats this type as opaque.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ProductUserId([u8; 16]);

impl ProductUserId {
    /// Construct from raw UUID bytes.
    #[must_use]
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// Borrow the underlying UUID bytes.
    #[must_use]
    pub const fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

/// Opaque, server-issued account binding for offline partitioning (ADR-0007).
///
/// This is a feature-scoped public partition identifier, not authentication or
/// authorization authority. It is never derived from [`ProductUserId`].
///
/// Debug output is fully redacted so ordinary logs cannot leak the value.
#[derive(Clone, Copy, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct AccountBindingId([u8; 16]);

impl AccountBindingId {
    /// Generate a fresh UUIDv4 with an RFC-compatible variant using CSPRNG.
    ///
    /// Trusted server generation only. Never derive from [`ProductUserId`].
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0_u8; 16];
        SysRng
            .try_fill_bytes(&mut bytes)
            .expect("OS randomness unavailable");
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        Self(bytes)
    }

    /// Restore a persisted UUID, accepting only RFC-compatible UUIDv4.
    pub fn try_from_persisted_uuid_bytes(bytes: [u8; 16]) -> Result<Self, AccountBindingIdError> {
        validate_uuid_v4(&bytes)?;
        Ok(Self(bytes))
    }

    /// Parse canonical lowercase hyphenated UUID text from the public wire form.
    pub fn try_from_canonical_uuid_text(value: &str) -> Result<Self, AccountBindingIdError> {
        let bytes = value.as_bytes();
        if bytes.len() != 36
            || bytes[8] != b'-'
            || bytes[13] != b'-'
            || bytes[18] != b'-'
            || bytes[23] != b'-'
        {
            return Err(AccountBindingIdError::MalformedRepresentation);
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
                _ => return Err(AccountBindingIdError::MalformedRepresentation),
            };
            if let Some(first) = high.take() {
                decoded[output] = (first << 4) | nibble;
                output += 1;
            } else {
                high = Some(nibble);
            }
        }
        if output != decoded.len() || high.is_some() {
            return Err(AccountBindingIdError::MalformedRepresentation);
        }
        Self::try_from_persisted_uuid_bytes(decoded)
    }

    /// Exact 16 UUID bytes in RFC/network order for persistence and digests.
    #[must_use]
    pub const fn as_uuid_bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Canonical lowercase hyphenated UUID text for wire responses.
    #[must_use]
    pub fn to_canonical_uuid_text(&self) -> String {
        let b = &self.0;
        format!(
            "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-\
             {:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            b[0],
            b[1],
            b[2],
            b[3],
            b[4],
            b[5],
            b[6],
            b[7],
            b[8],
            b[9],
            b[10],
            b[11],
            b[12],
            b[13],
            b[14],
            b[15],
        )
    }
}

impl fmt::Debug for AccountBindingId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AccountBindingId([REDACTED])")
    }
}

/// Bounded construction failures without exposing UUID bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountBindingIdError {
    /// Bytes are not an RFC-compatible UUIDv4.
    InvalidUuidVersion,
    /// Wire or persisted text representation is malformed.
    MalformedRepresentation,
}

fn validate_uuid_v4(bytes: &[u8; 16]) -> Result<(), AccountBindingIdError> {
    let version = bytes[6] >> 4;
    let variant = bytes[8] & 0xc0;
    if version != 4 || variant != 0x80 {
        return Err(AccountBindingIdError::InvalidUuidVersion);
    }
    Ok(())
}

/// Instant from the authoritative server clock (UTC microseconds since Unix epoch).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ServerInstant {
    unix_micros: i64,
}

impl ServerInstant {
    /// Construct from UTC microseconds since the Unix epoch.
    #[must_use]
    pub const fn from_unix_micros(unix_micros: i64) -> Self {
        Self { unix_micros }
    }

    /// UTC microseconds since the Unix epoch.
    #[must_use]
    pub const fn as_unix_micros(self) -> i64 {
        self.unix_micros
    }
}

/// Abstraction over authoritative server time.
pub trait ServerClock {
    /// Current server instant used for commits, expiry, and outcome windows.
    fn now(&self) -> ServerInstant;
}

#[cfg(test)]
mod account_binding_id_tests {
    use super::{AccountBindingId, AccountBindingIdError, ProductUserId};
    use std::any::type_name;
    use std::collections::HashSet;

    fn assert_uuid_v4(bytes: &[u8; 16]) {
        assert_eq!(bytes[6] >> 4, 4, "version must be 4");
        assert_eq!(bytes[8] & 0xc0, 0x80, "RFC variant must be 10xx");
    }

    #[test]
    fn account_binding_id_generate_is_uuid_v4() {
        let binding = AccountBindingId::generate();
        assert_uuid_v4(binding.as_uuid_bytes());
    }

    #[test]
    fn account_binding_id_persisted_valid_uuid_v4_is_accepted() {
        let generated = AccountBindingId::generate();
        let restored =
            AccountBindingId::try_from_persisted_uuid_bytes(*generated.as_uuid_bytes()).unwrap();
        assert_eq!(restored, generated);
    }

    #[test]
    fn account_binding_id_rejects_non_v4_persisted_uuid() {
        let mut bytes = *AccountBindingId::generate().as_uuid_bytes();
        bytes[6] = (bytes[6] & 0x0f) | 0x10; // version 1
        assert_eq!(
            AccountBindingId::try_from_persisted_uuid_bytes(bytes),
            Err(AccountBindingIdError::InvalidUuidVersion)
        );
    }

    #[test]
    fn account_binding_id_rejects_malformed_wire_text() {
        assert_eq!(
            AccountBindingId::try_from_canonical_uuid_text("not-a-uuid"),
            Err(AccountBindingIdError::MalformedRepresentation)
        );
        assert_eq!(
            AccountBindingId::try_from_canonical_uuid_text("ABCDEF01-2345-4789-ABCD-EF0123456789"),
            Err(AccountBindingIdError::MalformedRepresentation),
            "uppercase hex is rejected; wire form is lowercase only"
        );
    }

    #[test]
    fn account_binding_id_rejects_non_v4_wire_text() {
        // version nibble is 1 (digit after second hyphen group start).
        assert_eq!(
            AccountBindingId::try_from_canonical_uuid_text("12345678-1234-1234-8234-123456789abc"),
            Err(AccountBindingIdError::InvalidUuidVersion)
        );
    }

    #[test]
    fn account_binding_id_bytes_round_trip_and_wire_round_trip() {
        let original = AccountBindingId::generate();
        let via_bytes =
            AccountBindingId::try_from_persisted_uuid_bytes(*original.as_uuid_bytes()).unwrap();
        let via_text =
            AccountBindingId::try_from_canonical_uuid_text(&original.to_canonical_uuid_text())
                .unwrap();
        assert_eq!(via_bytes, original);
        assert_eq!(via_text, original);
        assert_eq!(via_bytes.as_uuid_bytes(), original.as_uuid_bytes());
    }

    #[test]
    fn account_binding_id_equality_and_hash_semantics() {
        let first = AccountBindingId::generate();
        let same = AccountBindingId::try_from_persisted_uuid_bytes(*first.as_uuid_bytes()).unwrap();
        let other = AccountBindingId::generate();
        assert_eq!(first, same);
        assert_ne!(first, other);
        let mut set = HashSet::new();
        assert!(set.insert(first));
        assert!(!set.insert(same));
        assert!(set.insert(other));
    }

    #[test]
    fn account_binding_id_debug_is_redacted() {
        let binding = AccountBindingId::generate();
        let rendered = format!("{binding:?}");
        assert_eq!(rendered, "AccountBindingId([REDACTED])");
        assert!(!rendered.contains(&binding.to_canonical_uuid_text()));
        let hex = binding
            .as_uuid_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert!(!rendered.contains(&hex));
    }

    #[test]
    fn account_binding_id_is_distinct_from_product_user_id_without_conversions() {
        assert_ne!(
            type_name::<AccountBindingId>(),
            type_name::<ProductUserId>(),
            "AccountBindingId and ProductUserId remain distinct types"
        );

        let source = include_str!("lib.rs");
        let production = source
            .split("#[cfg(test)]")
            .next()
            .expect("production source before tests");
        let forbidden = [
            format!(
                "impl From<{left}> for {right}",
                left = "AccountBindingId",
                right = "ProductUserId"
            ),
            format!(
                "impl From<{left}> for {right}",
                left = "ProductUserId",
                right = "AccountBindingId"
            ),
            format!(
                "impl Into<{right}> for {left}",
                left = "AccountBindingId",
                right = "ProductUserId"
            ),
            format!(
                "impl Into<{right}> for {left}",
                left = "ProductUserId",
                right = "AccountBindingId"
            ),
            "to_product_user_id".to_owned(),
            "as_product_user_id".to_owned(),
            "try_from_product_user_id".to_owned(),
            "from_product_user_id".to_owned(),
        ];
        for pattern in forbidden {
            assert!(
                !production.contains(&pattern),
                "production AccountBindingId API must not include `{pattern}`"
            );
        }
    }
}
