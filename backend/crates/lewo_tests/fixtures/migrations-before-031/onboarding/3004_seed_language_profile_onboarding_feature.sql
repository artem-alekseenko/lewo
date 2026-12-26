-- Reviewed onboarding feature-enablement seed (T122 / FR-EXP-001 / ADR-0002).
--
-- Ledger order: 3001 / 3002 / 3003 / 3004 / 3005. This seed follows
-- 3003_add_account_binding_id.sql and does not seed experiment configuration
-- (that remains 3005). Feature enablement is a separate concept from experiment
-- assignment (ADR-0005). No AccountBindingId is created here (ADR-0007).
--
-- Reviewed row:
--   feature_key            = language-profile-onboarding-enabled
--   enabled                = true
--   default_behavior       = guided
--   configuration_version  = v1
--
-- Missing row: insert the reviewed configuration.
-- Matching reviewed configuration: leave the row unchanged (including updated_at).
-- Incompatible stored configuration: fail closed with a bounded diagnostic and
-- do not overwrite drifted values. SQLx applies this simple migration in one
-- transaction.

DO $$
DECLARE
    existing_enabled boolean;
    existing_default_behavior text;
    existing_configuration_version text;
BEGIN
    SELECT enabled, default_behavior, configuration_version
      INTO existing_enabled, existing_default_behavior, existing_configuration_version
      FROM onboarding.onboarding_feature_configurations
     WHERE feature_key = 'language-profile-onboarding-enabled';

    IF NOT FOUND THEN
        INSERT INTO onboarding.onboarding_feature_configurations (
            feature_key,
            enabled,
            default_behavior,
            configuration_version,
            updated_at
        ) VALUES (
            'language-profile-onboarding-enabled',
            true,
            'guided',
            'v1',
            now()
        );
    ELSIF existing_enabled IS DISTINCT FROM true
        OR existing_default_behavior IS DISTINCT FROM 'guided'
        OR existing_configuration_version IS DISTINCT FROM 'v1'
    THEN
        RAISE EXCEPTION USING
            ERRCODE = 'check_violation',
            MESSAGE = 'onboarding feature seed rejected: language-profile-onboarding-enabled configuration drift';
    END IF;
END
$$;
