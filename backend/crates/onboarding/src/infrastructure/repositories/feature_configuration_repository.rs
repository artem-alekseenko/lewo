//! SQLx adapter for the single onboarding feature-enablement row.
//!
//! Reads only `onboarding.onboarding_feature_configurations` for
//! `language-profile-onboarding-enabled`. Experiment configuration is a separate
//! persistence concept (FR-EXP-001, ADR-0002) and is never joined, loaded, or
//! interpreted here. Missing configuration is `Ok(None)`; this adapter does not
//! invent an enabled default.

use async_trait::async_trait;
use shared_kernel::ServerInstant;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Row};

use crate::application::ports::feature_configuration_repository::{
    FeatureConfiguration, FeatureConfigurationRepository, FeatureConfigurationRepositoryError,
    FeatureConfigurationVersion, FeatureDefaultBehavior, LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY,
    LanguageProfileOnboardingFeatureKey,
};

/// PostgreSQL implementation of [`FeatureConfigurationRepository`].
///
/// Construction is crate-private until T125 registers this adapter. Composition
/// later supplies the onboarding schema-scoped pool's inner [`PgPool`].
#[derive(Clone)]
pub(crate) struct SqlxFeatureConfigurationRepository {
    pool: PgPool,
}

impl SqlxFeatureConfigurationRepository {
    #[must_use]
    pub(crate) fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl FeatureConfigurationRepository for SqlxFeatureConfigurationRepository {
    async fn load_language_profile_onboarding_feature(
        &self,
    ) -> Result<Option<FeatureConfiguration>, FeatureConfigurationRepositoryError> {
        let rows = sqlx::query(
            "SELECT feature_key,
                    enabled,
                    default_behavior,
                    configuration_version,
                    (EXTRACT(EPOCH FROM updated_at) * 1000000)::bigint AS updated_at_micros
               FROM onboarding.onboarding_feature_configurations
              WHERE feature_key = $1
              LIMIT 2",
        )
        .bind(LANGUAGE_PROFILE_ONBOARDING_FEATURE_KEY)
        .fetch_all(&self.pool)
        .await
        .map_err(|_| FeatureConfigurationRepositoryError::Unavailable)?;

        match rows.as_slice() {
            [] => Ok(None),
            [row] => Ok(Some(parse_feature_configuration(row)?)),
            _ => Err(FeatureConfigurationRepositoryError::CorruptStoredState),
        }
    }
}

fn parse_feature_configuration(
    row: &PgRow,
) -> Result<FeatureConfiguration, FeatureConfigurationRepositoryError> {
    let feature_key_text: String = row
        .try_get("feature_key")
        .map_err(|_| FeatureConfigurationRepositoryError::CorruptStoredState)?;
    let feature_key = LanguageProfileOnboardingFeatureKey::try_from_stored(&feature_key_text)?;
    let enabled: bool = row
        .try_get("enabled")
        .map_err(|_| FeatureConfigurationRepositoryError::CorruptStoredState)?;
    let default_behavior_text: String = row
        .try_get("default_behavior")
        .map_err(|_| FeatureConfigurationRepositoryError::CorruptStoredState)?;
    let default_behavior = FeatureDefaultBehavior::try_from_stored(&default_behavior_text)?;
    let configuration_version_text: String = row
        .try_get("configuration_version")
        .map_err(|_| FeatureConfigurationRepositoryError::CorruptStoredState)?;
    let configuration_version =
        FeatureConfigurationVersion::try_from_stored(&configuration_version_text)?;
    let updated_at_micros: i64 = row
        .try_get("updated_at_micros")
        .map_err(|_| FeatureConfigurationRepositoryError::CorruptStoredState)?;
    Ok(FeatureConfiguration::new(
        feature_key,
        enabled,
        default_behavior,
        configuration_version,
        ServerInstant::from_unix_micros(updated_at_micros),
    ))
}
