//! Controllable and fixed clocks for tests.

use shared_kernel::{ServerClock, ServerInstant};
use std::sync::atomic::{AtomicI64, Ordering};

/// Clock that always returns a fixed instant.
#[derive(Debug)]
pub struct FixedClock {
    instant: ServerInstant,
}

impl FixedClock {
    #[must_use]
    pub const fn new(instant: ServerInstant) -> Self {
        Self { instant }
    }

    #[must_use]
    pub const fn from_unix_micros(unix_micros: i64) -> Self {
        Self::new(ServerInstant::from_unix_micros(unix_micros))
    }
}

impl ServerClock for FixedClock {
    fn now(&self) -> ServerInstant {
        self.instant
    }
}

/// Advanceable test clock backed by an atomic microsecond counter.
#[derive(Debug)]
pub struct ControllableClock {
    unix_micros: AtomicI64,
}

impl ControllableClock {
    #[must_use]
    pub fn new(unix_micros: i64) -> Self {
        Self {
            unix_micros: AtomicI64::new(unix_micros),
        }
    }

    /// Advance the clock by `delta_micros` (may be negative).
    pub fn advance_micros(&self, delta_micros: i64) {
        self.unix_micros.fetch_add(delta_micros, Ordering::SeqCst);
    }

    /// Set the clock to an absolute UTC microsecond instant.
    pub fn set_unix_micros(&self, unix_micros: i64) {
        self.unix_micros.store(unix_micros, Ordering::SeqCst);
    }
}

impl ServerClock for ControllableClock {
    fn now(&self) -> ServerInstant {
        ServerInstant::from_unix_micros(self.unix_micros.load(Ordering::SeqCst))
    }
}
