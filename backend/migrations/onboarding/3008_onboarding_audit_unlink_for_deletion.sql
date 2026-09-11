-- Account-deletion exception for onboarding audit personal-link unlink (T261).
--
-- `onboarding_audit_records` remain append-only security facts. The 3002 trigger
-- forbade every UPDATE, which blocked CL-001/FR-SEC-007 owner-link removal.
-- This replacement permits only `product_user_id: <uuid> → NULL` when every other
-- column is unchanged. Relink, owner reassignment, and edits of bounded facts
-- still fail closed. The shared `forbid_append_only_mutation` trigger on other
-- append-only tables is unchanged.

CREATE OR REPLACE FUNCTION onboarding.enforce_onboarding_audit_append_only_except_owner_unlink()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF OLD.product_user_id IS NOT NULL
        AND NEW.product_user_id IS NULL
        AND NEW.audit_id IS NOT DISTINCT FROM OLD.audit_id
        AND NEW.occurred_at IS NOT DISTINCT FROM OLD.occurred_at
        AND NEW.category IS NOT DISTINCT FROM OLD.category
        AND NEW.outcome IS NOT DISTINCT FROM OLD.outcome
        AND NEW.reason IS NOT DISTINCT FROM OLD.reason
        AND NEW.document_id IS NOT DISTINCT FROM OLD.document_id
        AND NEW.assignment_id IS NOT DISTINCT FROM OLD.assignment_id
        AND NEW.correlation_id IS NOT DISTINCT FROM OLD.correlation_id
        AND NEW.rule_version IS NOT DISTINCT FROM OLD.rule_version
        AND NEW.details IS NOT DISTINCT FROM OLD.details
    THEN
        RETURN NEW;
    END IF;

    RAISE EXCEPTION 'onboarding_audit_records rows are append-only; UPDATE is not permitted';
END;
$$;

DROP TRIGGER onboarding_audit_records_append_only_trg
    ON onboarding.onboarding_audit_records;

CREATE TRIGGER onboarding_audit_records_append_only_trg
    BEFORE UPDATE ON onboarding.onboarding_audit_records
    FOR EACH ROW
    EXECUTE PROCEDURE onboarding.enforce_onboarding_audit_append_only_except_owner_unlink();
