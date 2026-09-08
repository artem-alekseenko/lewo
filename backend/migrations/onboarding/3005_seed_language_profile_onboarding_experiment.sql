-- Reviewed onboarding experiment-configuration seed (T149 / FR-EXP-002..004 /
-- ADR-0005 / ADR-0002 / ADR-0007).
--
-- Ledger order: 3001 / 3002 / 3003 / 3004 / 3005. This seed follows
-- 3004_seed_language_profile_onboarding_feature.sql and is not a guided-MVP
-- dependency. Feature enablement remains a separate concept from experiment
-- assignment (FR-EXP-001, ADR-0005). No AccountBindingId is created here
-- (ADR-0007).
--
-- Reviewed row:
--   experiment_id            = language-profile-onboarding-layout
--   experiment_version      = 1
--   status                  = draft (initial non-active)
--   guided_weight_bps       = 5000
--   compact_weight_bps      = 5000
--   assignment_rule_version  = layout-v1
--   outcome_window           = 24 hours
--   review_window            = 90 days
--
-- Missing row: insert the reviewed configuration.
-- Matching reviewed configuration: leave the row unchanged (including updated_at).
-- Incompatible stored configuration: fail closed with a bounded diagnostic and
-- do not overwrite drifted values. SQLx applies this simple migration in one
-- transaction.

DO $$
DECLARE
    existing_status text;
    existing_guided_weight_bps integer;
    existing_compact_weight_bps integer;
    existing_assignment_rule_version text;
    existing_outcome_window interval;
    existing_review_window interval;
BEGIN
    SELECT status,
           guided_weight_bps,
           compact_weight_bps,
           assignment_rule_version,
           outcome_window,
           review_window
      INTO existing_status,
           existing_guided_weight_bps,
           existing_compact_weight_bps,
           existing_assignment_rule_version,
           existing_outcome_window,
           existing_review_window
      FROM onboarding.experiment_configurations
     WHERE experiment_id = 'language-profile-onboarding-layout'
       AND experiment_version = 1;

    IF NOT FOUND THEN
        INSERT INTO onboarding.experiment_configurations (
            experiment_id,
            experiment_version,
            status,
            guided_weight_bps,
            compact_weight_bps,
            assignment_rule_version,
            outcome_window,
            review_window,
            started_at,
            stopped_at,
            stop_reason,
            updated_at
        ) VALUES (
            'language-profile-onboarding-layout',
            1,
            'draft',
            5000,
            5000,
            'layout-v1',
            INTERVAL '24 hours',
            INTERVAL '90 days',
            NULL,
            NULL,
            NULL,
            now()
        );
    ELSIF existing_status IS DISTINCT FROM 'draft'
        OR existing_guided_weight_bps IS DISTINCT FROM 5000
        OR existing_compact_weight_bps IS DISTINCT FROM 5000
        OR existing_assignment_rule_version IS DISTINCT FROM 'layout-v1'
        OR existing_outcome_window IS DISTINCT FROM INTERVAL '24 hours'
        OR existing_review_window IS DISTINCT FROM INTERVAL '90 days'
    THEN
        RAISE EXCEPTION USING
            ERRCODE = 'check_violation',
            MESSAGE = 'onboarding experiment seed rejected: language-profile-onboarding-layout configuration drift';
    END IF;
END
$$;
