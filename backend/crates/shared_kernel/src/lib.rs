//! Minimal shared kernel: product-generated identifiers and server-time primitives.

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
