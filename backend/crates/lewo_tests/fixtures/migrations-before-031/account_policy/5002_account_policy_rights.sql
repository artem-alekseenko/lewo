-- Feature 004 / T014. Additive owner export/deletion/retention privileges.
-- Runtime still has no table DELETE/TRUNCATE (T004). Owner erase and security-audit
-- expiry run as table-owner SECURITY DEFINER functions. Evidence is never expired
-- here: that inventory remains an owner production gate (FR-016, threat-privacy.md).
-- No legal document seed.

CREATE FUNCTION account_policy.erase_principal(p_key text)
RETURNS bigint
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO account_policy, pg_catalog
AS $$
DECLARE
    removed bigint := 0;
    n bigint;
BEGIN
    IF p_key IS NULL OR p_key !~ '^ap1:[a-f0-9]{64}$' THEN
        RAISE EXCEPTION 'invalid principal key' USING ERRCODE = '22023';
    END IF;

    DELETE FROM account_policy.application_attempts AS attempts
     USING account_policy.decision_revisions AS decisions
     WHERE attempts.decision_revision = decisions.revision
       AND decisions.principal_key = p_key;
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed + n;

    DELETE FROM account_policy.decision_revisions
     WHERE principal_key = p_key;
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed + n;

    DELETE FROM account_policy.evidence_events
     WHERE principal_key = p_key;
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed + n;

    DELETE FROM account_policy.entitlement_revisions
     WHERE principal_key = p_key;
    GET DIAGNOSTICS n = ROW_COUNT;
    removed := removed + n;

    RETURN removed;
END;
$$;

CREATE FUNCTION account_policy.expire_security_audit(
    p_cutoff_micros bigint,
    p_limit integer
)
RETURNS bigint
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO account_policy, pg_catalog
AS $$
DECLARE
    removed bigint := 0;
BEGIN
    IF p_cutoff_micros IS NULL OR p_limit IS NULL OR p_limit <= 0 THEN
        RAISE EXCEPTION 'invalid retention batch' USING ERRCODE = '22023';
    END IF;

    -- Operational provision-attempt history only. Consent evidence is not selected.
    WITH expired AS (
        SELECT revision
          FROM account_policy.application_attempts
         WHERE recorded_at <= TIMESTAMPTZ 'epoch' + p_cutoff_micros * INTERVAL '1 microsecond'
         ORDER BY recorded_at ASC, revision ASC
         LIMIT p_limit
         FOR UPDATE SKIP LOCKED
    )
    DELETE FROM account_policy.application_attempts
     WHERE revision IN (SELECT revision FROM expired);
    GET DIAGNOSTICS removed = ROW_COUNT;
    RETURN removed;
END;
$$;

ALTER FUNCTION account_policy.erase_principal(text) OWNER TO lewo_account_policy_migration;
ALTER FUNCTION account_policy.expire_security_audit(bigint, integer)
  OWNER TO lewo_account_policy_migration;

REVOKE ALL ON FUNCTION account_policy.erase_principal(text) FROM PUBLIC;
REVOKE ALL ON FUNCTION account_policy.expire_security_audit(bigint, integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION account_policy.erase_principal(text)
  TO lewo_account_policy_runtime;
GRANT EXECUTE ON FUNCTION account_policy.expire_security_audit(bigint, integer)
  TO lewo_account_policy_runtime;
