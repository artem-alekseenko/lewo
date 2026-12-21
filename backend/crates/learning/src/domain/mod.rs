//! Domain layer for `learning`.
//!
//! Framework-independent product rules and value types.
//! May depend on `std` and approved `shared_kernel` abstractions only.
//!
//! Must not import Axum, SQLx, Serde wire-model derives, Firebase, OpenTelemetry,
//! HTTP, database, runtime configuration, or other modules' infrastructure/interface.

/// Declares an opaque UUID identifier (ADR 0002: knowledge and language profile records
/// are referenced only by opaque identifiers).
macro_rules! uuid_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Constructs from raw UUID bytes.
            #[must_use]
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// Borrows the underlying UUID bytes.
            #[must_use]
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }
    };
}

pub mod learning_unit;
pub mod operation;
