-- Immediate protection-regression stop of new experimental delivery (T177 /
-- FR-EXP-014 / FR-EXP-015 / FM-EXP-003 / ADR-0002).
--
-- Ledger order: 3001 / 3002 / 3003 / 3004 / 3005 / 3006 / 3007. This follows
-- the assignment Active-lock trigger `3006` and adds no seed data.
--
-- `lewo_onboarding` has SELECT-only on `experiment_configurations`, so it cannot
-- UPDATE that row or take `FOR UPDATE` itself. A table-owner SECURITY DEFINER
-- function performs the Active → Stopped transition with `protection_regression`
-- and takes `FOR UPDATE`, which conflicts with the assignment-insert `FOR SHARE`
-- lock from `3006`. A concurrent assignment therefore waits until this stop
-- commits, then sees a non-Active row and refuses new delivery.
--
-- Runtime EXECUTE is granted later in `_roles/4005` after the capability role
-- exists. SQLx applies this simple migration in one transaction.

CREATE OR REPLACE FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
RETURNS text
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO onboarding, pg_catalog
AS $$
DECLARE
    current_status text;
BEGIN
    SELECT status
      INTO current_status
      FROM onboarding.experiment_configurations
     WHERE experiment_id = 'language-profile-onboarding-layout'
       AND experiment_version = 1
       FOR UPDATE;

    IF NOT FOUND THEN
        RETURN 'already_inactive';
    END IF;

    IF current_status IS DISTINCT FROM 'active' THEN
        RETURN 'already_inactive';
    END IF;

    UPDATE onboarding.experiment_configurations
       SET status = 'stopped',
           stopped_at = pg_catalog.clock_timestamp(),
           stop_reason = 'protection_regression',
           updated_at = pg_catalog.clock_timestamp()
     WHERE experiment_id = 'language-profile-onboarding-layout'
       AND experiment_version = 1
       AND status = 'active';

    IF NOT FOUND THEN
        RETURN 'already_inactive';
    END IF;

    RETURN 'stopped';
END;
$$;

REVOKE ALL ON FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
    FROM PUBLIC;
