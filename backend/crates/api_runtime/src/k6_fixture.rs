//! Explicit non-production policy-principal fixture for the k6 capacity run.
//!
//! This module is absent unless the `k6-fixture` feature is enabled. It accepts only the
//! bounded issuer/subject manifest produced by `deploy/k6-fixture`, constructs synthetic
//! identities through the feature-gated seam, and writes exclusively through
//! [`IdentityRuntime::provision_policy_principal`].

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use identity_access::application::ports::{
    AdultEligibilityDecision, ProductAccessDecision, ProvisionPolicyPrincipalCommand,
    RequiredConsentDecision,
};
use identity_access::domain::product_user::PolicyLifecycle;
use identity_access::interface::identity_runtime::IdentityRuntime;
use serde::Deserialize;
use shared_kernel::{ServerClock, ServerInstant};
use thiserror::Error;

use crate::config::{
    EnvSettingsSource, RuntimeSettings, SchemaScopedPoolSet, load_hmac_secret_bytes,
};

const SCHEMA_VERSION: &str = "lewo-k6-identities/1";
const MAX_IDENTITIES: usize = 100;
const EVIDENCE_VALIDITY_MICROS: i64 = 24 * 60 * 60 * 1_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureAction {
    Provision,
    Cleanup,
}

impl FixtureAction {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Provision => "provision",
            Self::Cleanup => "cleanup",
        }
    }

    const fn policy_version(self) -> &'static str {
        match self {
            Self::Provision => "k6-fixture-v1",
            Self::Cleanup => "k6-fixture-v1-cleanup",
        }
    }
}

#[derive(Debug, Error)]
pub enum FixtureError {
    #[error("fixture manifest is unreadable or invalid")]
    InvalidManifest,
    #[error("fixture runtime configuration is invalid")]
    InvalidConfiguration,
    #[error("fixture identity dependency is unavailable")]
    DependencyUnavailable,
    #[error("fixture policy provisioning failed")]
    ProvisioningFailed,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixtureManifest {
    schema_version: String,
    run_id: String,
    project_id: String,
    users: Vec<FixtureIdentity>,
}

#[derive(Deserialize)]
struct FixtureIdentity {
    issuer: String,
    subject: String,
}

struct WallClock;

impl ServerClock for WallClock {
    fn now(&self) -> ServerInstant {
        let micros = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| i64::try_from(elapsed.as_micros()).ok())
            .unwrap_or(0);
        ServerInstant::from_unix_micros(micros)
    }
}

pub async fn run_fixture(
    action: FixtureAction,
    manifest_path: &Path,
) -> Result<FixtureSummary, FixtureError> {
    let manifest = load_manifest(manifest_path)?;
    let settings = RuntimeSettings::load(&EnvSettingsSource)
        .map_err(|_| FixtureError::InvalidConfiguration)?;
    if manifest.project_id != settings.firebase_trust.project_id {
        return Err(FixtureError::InvalidManifest);
    }
    let expected_issuer = format!("https://securetoken.google.com/{}", manifest.project_id);
    if manifest
        .users
        .iter()
        .any(|identity| identity.issuer != expected_issuer)
    {
        return Err(FixtureError::InvalidManifest);
    }

    let pools = SchemaScopedPoolSet::from_settings(&settings)
        .map_err(|_| FixtureError::InvalidConfiguration)?;
    let secret = load_hmac_secret_bytes(&settings.key_material.deleted_identity_hmac_path)
        .map_err(|_| FixtureError::InvalidConfiguration)?;
    let clock: Arc<dyn ServerClock + Send + Sync> = Arc::new(WallClock);
    let identity = IdentityRuntime::new(
        pools.identity_access.pool().clone(),
        secret,
        Arc::clone(&clock),
        settings.retention.deleted_identity_non_rebinding,
    )
    .map_err(|_| FixtureError::InvalidConfiguration)?;
    identity
        .validate_tombstone_coverage()
        .await
        .map_err(|_| FixtureError::DependencyUnavailable)?;

    let now = clock.now();
    let valid_until = ServerInstant::from_unix_micros(
        now.as_unix_micros()
            .checked_add(EVIDENCE_VALIDITY_MICROS)
            .ok_or(FixtureError::InvalidConfiguration)?,
    );
    for fixture_identity in &manifest.users {
        let external_identity =
            identity_access::application::ports::ExternalIdentity::synthetic_for_tests(
                fixture_identity.issuer.clone(),
                fixture_identity.subject.clone(),
            )
            .map_err(|_| FixtureError::InvalidManifest)?;
        let (lifecycle, product_access, required_consent) = match action {
            FixtureAction::Provision => (
                PolicyLifecycle::Active,
                ProductAccessDecision::Allowed,
                RequiredConsentDecision::Satisfied,
            ),
            FixtureAction::Cleanup => (
                PolicyLifecycle::Deleted,
                ProductAccessDecision::Denied,
                RequiredConsentDecision::Unsatisfied,
            ),
        };
        identity
            .provision_policy_principal(ProvisionPolicyPrincipalCommand {
                external_identity,
                source_version: format!("k6-fixture/{}/{}", manifest.run_id, action.as_str()),
                lifecycle,
                product_access,
                required_consent,
                adult_eligibility: AdultEligibilityDecision::Unknown,
                adult_evidence: None,
                policy_version: action.policy_version().to_owned(),
                decided_at: now,
                valid_until,
            })
            .await
            .map_err(|_| FixtureError::ProvisioningFailed)?;
    }

    Ok(FixtureSummary {
        action,
        count: manifest.users.len(),
    })
}

fn load_manifest(path: &Path) -> Result<FixtureManifest, FixtureError> {
    let bytes = std::fs::read(path).map_err(|_| FixtureError::InvalidManifest)?;
    if bytes.len() > 128 * 1024 {
        return Err(FixtureError::InvalidManifest);
    }
    let manifest: FixtureManifest =
        serde_json::from_slice(&bytes).map_err(|_| FixtureError::InvalidManifest)?;
    if manifest.schema_version != SCHEMA_VERSION
        || manifest.run_id.is_empty()
        || manifest.run_id.chars().count() > 96
        || manifest.run_id.chars().any(char::is_control)
        || manifest.project_id.is_empty()
        || manifest.users.is_empty()
        || manifest.users.len() > MAX_IDENTITIES
    {
        return Err(FixtureError::InvalidManifest);
    }
    let mut subjects = HashSet::with_capacity(manifest.users.len());
    if manifest
        .users
        .iter()
        .any(|identity| !subjects.insert(identity.subject.as_str()))
    {
        return Err(FixtureError::InvalidManifest);
    }
    Ok(manifest)
}

pub struct FixtureSummary {
    action: FixtureAction,
    count: usize,
}

impl fmt::Display for FixtureSummary {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{{\"status\":\"ok\",\"action\":\"{}\",\"count\":{}}}",
            self.action.as_str(),
            self.count
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_contains_no_identity_material() {
        let rendered = FixtureSummary {
            action: FixtureAction::Provision,
            count: 25,
        }
        .to_string();
        assert_eq!(
            rendered,
            r#"{"status":"ok","action":"provision","count":25}"#
        );
        assert!(!rendered.contains("issuer"));
        assert!(!rendered.contains("subject"));
    }

    #[test]
    fn cleanup_uses_superseding_policy_evidence() {
        assert_ne!(
            FixtureAction::Provision.policy_version(),
            FixtureAction::Cleanup.policy_version()
        );
    }
}
