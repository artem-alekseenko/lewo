//! Injected runtime-settings fixtures for integration tests only.
//!
//! Deterministic `MapSettingsSource` for the Phase 6 supplemental `runtime_*` suite in
//! `lewo_tests/tests/runtime_building_blocks.rs`.

use api_runtime::config::settings::MapSettingsSource;

/// Deterministic settings source for `runtime_*` suites (no process-env mutation).
#[must_use]
pub fn runtime_settings_fixture() -> MapSettingsSource {
    MapSettingsSource::new()
        .with(
            "LEWO_DATABASE_ACCOUNT_POLICY_URL",
            "postgres://account_policy_role:fixture-secret-d@127.0.0.1:5432/lewo",
        )
        .with("LEWO_FIREBASE_PROJECT_ID", "demo-project")
        .with("LEWO_TRUSTED_PROXY_PEER", "203.0.113.10")
        .with(
            "LEWO_KEY_DELETED_IDENTITY_HMAC_PATH",
            "/secrets/deleted-identity.hmac",
        )
        .with(
            "LEWO_KEY_OPERATION_DIGEST_HMAC_PATH",
            "/secrets/operation-digest.hmac",
        )
        .with(
            "LEWO_KEY_EVENT_DIGEST_HMAC_PATH",
            "/secrets/event-digest.hmac",
        )
        .with(
            "LEWO_KEY_TIMING_ANCHOR_HMAC_PATH",
            "/secrets/timing-anchor.hmac",
        )
        .with(
            "LEWO_DATABASE_IDENTITY_ACCESS_URL",
            "postgres://identity_role:fixture-secret-a@127.0.0.1:5432/lewo",
        )
        .with(
            "LEWO_DATABASE_LANGUAGE_PROFILE_URL",
            "postgres://profile_role:fixture-secret-b@127.0.0.1:5432/lewo",
        )
        .with(
            "LEWO_DATABASE_ONBOARDING_URL",
            "postgres://onboarding_role:fixture-secret-c@127.0.0.1:5432/lewo",
        )
        .with("LEWO_STATIC_ASSETS_ROOT", "/var/lewo/web/dist")
}
