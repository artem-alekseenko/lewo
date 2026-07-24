//! Test-only support helpers for `lewo_tests`.
//!
//! Production crates must not depend on this package.

pub mod architecture;
pub mod clock;
pub mod crypto;
pub mod fixtures;
pub mod http;
pub mod identity;
pub mod postgres;
pub mod process;
pub mod runtime_settings;

pub use runtime_settings::runtime_settings_fixture;

pub use clock::{ControllableClock, FixedClock};
pub use crypto::{TestHmacKey, load_probe_jwt_public_pem};
pub use fixtures::{
    FixtureError, FixtureLoader, contract_fixtures_root, lewo_test_fixtures_root,
    probe_fixtures_root,
};
pub use http::TestHttpClient;
pub use identity::{SyntheticAccount, synthetic_account, synthetic_owner};
pub use postgres::{IsolatedDatabase, PostgresTestEnv};
pub use process::{
    BoundedCommand, CommandFailure, ensure_dir, redact_secrets, require_pass, run_bounded_command,
};
