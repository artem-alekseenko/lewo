-- Serialize assignment insert with experiment lifecycle transitions (T154 /
-- FR-EXP-015 / ADR-0002).
--
-- Ledger order: 3001 / 3002 / 3003 / 3004 / 3005 / 3006. This follows the
-- reviewed experiment seed `3005` and adds no seed data.
--
-- `lewo_onboarding` has SELECT-only on `experiment_configurations`, so it cannot
-- take `FOR SHARE` itself (PostgreSQL requires the table UPDATE privilege).
-- A table-owner SECURITY DEFINER trigger takes that share lock during INSERT.
-- A concurrent stop therefore waits until the assignment transaction commits,
-- or the insert is cancelled when the locked row is no longer Active.
--
-- SQLx applies this simple migration in one transaction.

CREATE OR REPLACE FUNCTION onboarding.enforce_experiment_assignment_active_lock()
RETURNS trigger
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
     WHERE experiment_id = NEW.experiment_id
       AND experiment_version = NEW.experiment_version
       FOR SHARE;

    IF current_status IS DISTINCT FROM 'active' THEN
        RETURN NULL;
    END IF;

    RETURN NEW;
END;
$$;

REVOKE ALL ON FUNCTION onboarding.enforce_experiment_assignment_active_lock() FROM PUBLIC;

DROP TRIGGER IF EXISTS experiment_assignments_require_active_trg
    ON onboarding.experiment_assignments;

CREATE TRIGGER experiment_assignments_require_active_trg
    BEFORE INSERT ON onboarding.experiment_assignments
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_experiment_assignment_active_lock();
