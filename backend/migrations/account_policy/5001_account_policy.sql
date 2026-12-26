-- Initial account_policy schema (feature 031, FR-007): the present form of features 004 and 006.
-- Owned business state (5xxx band), owner erase and retention functions, and a documents
-- source check that admits https://lewo.app and https://test.lewo.app legal pages.
-- Append-only history except decision applied/superseded bookkeeping (DM-004, FM-005).
-- No approved legal document seed (FR-012). Roles are cluster-wide NOLOGIN capabilities;
-- LOGIN membership stays outside reviewed SQL (ADR-0001, FR-008, FR-009).
-- search_path on NOLOGIN roles is defense-in-depth only; runtime pools fix member sessions.

CREATE SCHEMA account_policy;
COMMENT ON SCHEMA account_policy IS
  'Owns append-only beta, documents, evidence, entitlements, decisions, and attempts.';
REVOKE ALL ON SCHEMA account_policy FROM PUBLIC;
REVOKE CREATE ON SCHEMA account_policy FROM PUBLIC;

DO $$
DECLARE
    role_name text;
    role_oid oid;
BEGIN
    FOREACH role_name IN ARRAY ARRAY[
        'lewo_account_policy_runtime',
        'lewo_account_policy_admin',
        'lewo_account_policy_migration'
    ]
    LOOP
        IF NOT EXISTS (
            SELECT 1
              FROM pg_catalog.pg_roles
             WHERE rolname = role_name
        ) THEN
            EXECUTE pg_catalog.format(
                'CREATE ROLE %I NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
                    NOREPLICATION NOBYPASSRLS',
                role_name
            );
        END IF;

        SELECT oid
          INTO role_oid
          FROM pg_catalog.pg_roles
         WHERE rolname = role_name;

        IF EXISTS (
            SELECT 1
              FROM pg_catalog.pg_roles
             WHERE oid = role_oid
               AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                    OR rolreplication OR rolbypassrls)
        ) THEN
            RAISE EXCEPTION '% has unsafe role attributes', role_name;
        END IF;
    END LOOP;
END
$$;

GRANT lewo_account_policy_migration TO CURRENT_USER;
GRANT USAGE ON SCHEMA account_policy TO lewo_account_policy_runtime, lewo_account_policy_admin;

CREATE TABLE account_policy.beta_revisions (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  ends_at bigint NOT NULL CHECK (ends_at > 0),
  operator_id varchar(128) NOT NULL CHECK (length(operator_id)>0),
  reason varchar(512) NOT NULL CHECK (length(reason)>0),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
-- FR-005 initial open-beta cutoff; audited business data, not production approval.
INSERT INTO account_policy.beta_revisions(ends_at,operator_id,reason)
VALUES ((extract(epoch FROM timestamptz '2027-12-30T21:00:00Z')*1000000)::bigint,
        'migration:004','Owner-selected initial open beta cutoff; not production approval');

CREATE TABLE account_policy.documents (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  purpose text NOT NULL CHECK (purpose IN ('terms','privacy')),
  version varchar(128) NOT NULL CHECK (length(version)>0),
  digest text NOT NULL CHECK (digest ~ '^[a-f0-9]{64}$'),
  effective_at bigint NOT NULL,
  locale varchar(35) NOT NULL CHECK (length(locale)>=2),
  -- Schema allowance is not registry acceptance (feature 006).
  source varchar(512) NOT NULL CONSTRAINT documents_source_origin_check CHECK (
    source ~ '^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$'
    OR source ~ '^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$'
  ),
  applicability text NOT NULL CHECK (applicability = 'all'),
  required boolean NOT NULL CHECK (required),
  approved boolean NOT NULL DEFAULT false,
  controller varchar(256) NOT NULL CHECK (length(controller)>0),
  contact varchar(256) NOT NULL CHECK (length(contact)>0),
  operator_id varchar(128) NOT NULL CHECK (length(operator_id)>0),
  reason varchar(512) NOT NULL CHECK (length(reason)>0),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  UNIQUE(purpose,version), UNIQUE(purpose,effective_at)
);
CREATE TABLE account_policy.evidence_events (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  principal_key text NOT NULL CHECK (principal_key ~ '^ap1:[a-f0-9]{64}$'),
  operation_id uuid NOT NULL,
  payload jsonb NOT NULL CHECK (octet_length(payload::text)<=8192),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp(),
  UNIQUE(principal_key,operation_id)
);
CREATE INDEX ON account_policy.evidence_events(principal_key,revision);
CREATE TABLE account_policy.entitlement_revisions (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  principal_key text NOT NULL CHECK (principal_key ~ '^ap1:[a-f0-9]{64}$'),
  status text NOT NULL CHECK (status IN ('granted','revoked')),
  starts_at bigint NOT NULL,
  ends_at bigint CHECK (ends_at > starts_at),
  operator_id varchar(128) NOT NULL CHECK (length(operator_id)>0),
  reason varchar(512) NOT NULL CHECK (length(reason)>0),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX ON account_policy.entitlement_revisions(principal_key,revision DESC);
CREATE TABLE account_policy.decision_revisions (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  principal_key text NOT NULL CHECK (principal_key ~ '^ap1:[a-f0-9]{64}$'),
  policy_version text NOT NULL,
  product_access text NOT NULL CHECK (product_access IN ('allowed','denied','unavailable')),
  required_consent text NOT NULL CHECK (required_consent IN ('satisfied','unsatisfied','unavailable')),
  decided_at bigint NOT NULL,
  valid_until bigint NOT NULL CHECK(valid_until>decided_at AND valid_until-decided_at<=240000000),
  source_version text NOT NULL DEFAULT 'account-policy-v1' CHECK(source_version='account-policy-v1'),
  applied_at timestamptz,
  superseded_at timestamptz,
  CONSTRAINT decision_revisions_policy_version_len_chk
    CHECK (char_length(policy_version) BETWEEN 1 AND 128),
  CONSTRAINT decision_revisions_policy_version_key UNIQUE (policy_version),
  UNIQUE(principal_key,decided_at)
);
CREATE INDEX ON account_policy.decision_revisions(principal_key,revision DESC);
CREATE TABLE account_policy.application_attempts (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  decision_revision bigint NOT NULL REFERENCES account_policy.decision_revisions(revision),
  outcome text NOT NULL CHECK(outcome IN ('applied','retry','expired')),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

-- Explicit per-table, per-verb grants. Runtime appends evidence/decisions/attempts and
-- may stamp applied/superseded bookkeeping only. Admin appends beta/documents/entitlements.
-- Neither role receives DELETE/TRUNCATE; migration retains ownership.
GRANT SELECT ON account_policy.beta_revisions,
  account_policy.documents,
  account_policy.evidence_events,
  account_policy.entitlement_revisions,
  account_policy.decision_revisions,
  account_policy.application_attempts TO lewo_account_policy_runtime;
GRANT INSERT ON account_policy.evidence_events, account_policy.decision_revisions,
  account_policy.application_attempts TO lewo_account_policy_runtime;
GRANT UPDATE (applied_at, superseded_at) ON account_policy.decision_revisions
  TO lewo_account_policy_runtime;
GRANT SELECT, INSERT ON account_policy.beta_revisions, account_policy.documents,
  account_policy.entitlement_revisions TO lewo_account_policy_admin;
GRANT USAGE ON SEQUENCE account_policy.beta_revisions_revision_seq,
  account_policy.documents_revision_seq, account_policy.entitlement_revisions_revision_seq
  TO lewo_account_policy_admin;
GRANT USAGE ON SEQUENCE account_policy.evidence_events_revision_seq,
  account_policy.decision_revisions_revision_seq, account_policy.application_attempts_revision_seq
  TO lewo_account_policy_runtime;
REVOKE UPDATE, DELETE, TRUNCATE ON account_policy.beta_revisions,
  account_policy.documents,
  account_policy.evidence_events,
  account_policy.entitlement_revisions,
  account_policy.application_attempts
  FROM lewo_account_policy_runtime, lewo_account_policy_admin;
REVOKE DELETE, TRUNCATE ON account_policy.decision_revisions
  FROM lewo_account_policy_runtime, lewo_account_policy_admin;
REVOKE UPDATE ON account_policy.decision_revisions FROM lewo_account_policy_admin;
GRANT UPDATE (applied_at, superseded_at) ON account_policy.decision_revisions
  TO lewo_account_policy_runtime;
REVOKE ALL ON ALL TABLES IN SCHEMA account_policy FROM PUBLIC;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA account_policy FROM PUBLIC;

ALTER SCHEMA account_policy OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.beta_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.documents OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.evidence_events OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.entitlement_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.decision_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.application_attempts OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.beta_revisions_revision_seq OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.documents_revision_seq OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.evidence_events_revision_seq OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.entitlement_revisions_revision_seq OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.decision_revisions_revision_seq OWNER TO lewo_account_policy_migration;
ALTER SEQUENCE account_policy.application_attempts_revision_seq OWNER TO lewo_account_policy_migration;

ALTER ROLE lewo_account_policy_runtime SET search_path TO account_policy, pg_catalog;
ALTER ROLE lewo_account_policy_admin SET search_path TO account_policy, pg_catalog;
ALTER ROLE lewo_account_policy_migration SET search_path TO account_policy, pg_catalog;

-- Cross-schema isolation: neither prior capabilities nor this module's roles share SQL.
REVOKE ALL ON SCHEMA account_policy FROM lewo_identity_access, lewo_language_profile,
  lewo_onboarding, lewo_catalogue_publisher;
REVOKE ALL ON ALL TABLES IN SCHEMA account_policy FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA account_policy FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA identity_access, language_profile, onboarding
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL TABLES IN SCHEMA language_profile
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL TABLES IN SCHEMA onboarding
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA identity_access
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA language_profile
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA onboarding
  FROM lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;

DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_account_policy_runtime';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_account_policy_admin';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_account_policy_migration';
    END IF;
END
$$;

-- Owner export/deletion/retention privileges. Runtime still has no table DELETE/TRUNCATE.
-- Owner erase and security-audit expiry run as table-owner SECURITY DEFINER functions.
-- Evidence is never expired here: that inventory remains an owner production gate
-- (FR-016, threat-privacy.md).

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
