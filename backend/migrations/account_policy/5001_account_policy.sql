-- Feature 004. Additive owned business state; no approved legal document seed.
CREATE SCHEMA account_policy;
REVOKE ALL ON SCHEMA account_policy FROM PUBLIC;
CREATE ROLE lewo_account_policy_runtime NOLOGIN;
CREATE ROLE lewo_account_policy_admin NOLOGIN;
CREATE ROLE lewo_account_policy_migration NOLOGIN;
GRANT lewo_account_policy_migration TO CURRENT_USER;
GRANT USAGE ON SCHEMA account_policy TO lewo_account_policy_runtime, lewo_account_policy_admin;

CREATE TABLE account_policy.beta_revisions (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  ends_at bigint NOT NULL CHECK (ends_at > 0),
  operator_id varchar(128) NOT NULL CHECK (length(operator_id)>0),
  reason varchar(512) NOT NULL CHECK (length(reason)>0),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
INSERT INTO account_policy.beta_revisions(ends_at,operator_id,reason)
VALUES ((extract(epoch FROM timestamptz '2026-12-30T21:00:00Z')*1000000)::bigint,
        'migration:004','Owner-selected initial open beta cutoff; not production approval');

CREATE TABLE account_policy.documents (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  purpose text NOT NULL CHECK (purpose IN ('terms','privacy')),
  version varchar(128) NOT NULL CHECK (length(version)>0),
  digest text NOT NULL CHECK (digest ~ '^[a-f0-9]{64}$'),
  effective_at bigint NOT NULL,
  locale varchar(35) NOT NULL CHECK (length(locale)>=2),
  source varchar(512) NOT NULL CHECK (source ~ '^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$'),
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
  product_access text NOT NULL CHECK (product_access IN ('allowed','denied','unavailable')),
  required_consent text NOT NULL CHECK (required_consent IN ('satisfied','unsatisfied','unavailable')),
  decided_at bigint NOT NULL,
  valid_until bigint NOT NULL CHECK(valid_until>decided_at AND valid_until-decided_at<=240000000),
  source_version text NOT NULL DEFAULT 'account-policy-v1' CHECK(source_version='account-policy-v1'),
  applied_at timestamptz,
  superseded_at timestamptz,
  UNIQUE(principal_key,decided_at)
);
CREATE INDEX ON account_policy.decision_revisions(principal_key,revision DESC);
CREATE TABLE account_policy.application_attempts (
  revision bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  decision_revision bigint NOT NULL REFERENCES account_policy.decision_revisions(revision),
  outcome text NOT NULL CHECK(outcome IN ('applied','retry','expired')),
  recorded_at timestamptz NOT NULL DEFAULT clock_timestamp()
);

-- Audit/business history is insert-only even for admin. Migration owner retains rights.
GRANT SELECT ON ALL TABLES IN SCHEMA account_policy TO lewo_account_policy_runtime;
GRANT INSERT ON account_policy.evidence_events,account_policy.decision_revisions,
  account_policy.application_attempts TO lewo_account_policy_runtime;
GRANT UPDATE(applied_at,superseded_at) ON account_policy.decision_revisions TO lewo_account_policy_runtime;
GRANT SELECT ON account_policy.beta_revisions,account_policy.documents,
  account_policy.entitlement_revisions TO lewo_account_policy_admin;
GRANT INSERT ON account_policy.beta_revisions,account_policy.documents,
  account_policy.entitlement_revisions TO lewo_account_policy_admin;
GRANT USAGE ON SEQUENCE account_policy.beta_revisions_revision_seq,
  account_policy.documents_revision_seq,account_policy.entitlement_revisions_revision_seq
  TO lewo_account_policy_admin;
GRANT USAGE ON SEQUENCE account_policy.evidence_events_revision_seq,
  account_policy.decision_revisions_revision_seq,account_policy.application_attempts_revision_seq
  TO lewo_account_policy_runtime;
REVOKE ALL ON ALL TABLES IN SCHEMA account_policy FROM PUBLIC;
REVOKE ALL ON ALL SEQUENCES IN SCHEMA account_policy FROM PUBLIC;

-- Narrow contribution for a future authorized data-rights orchestration boundary.
-- No public HTTP deletion UX is enabled by this function.
CREATE FUNCTION account_policy.erase_principal(subject_key text) RETURNS void
LANGUAGE plpgsql SECURITY DEFINER SET search_path=pg_catalog AS $$
BEGIN
  PERFORM pg_advisory_xact_lock(hashtextextended(subject_key,4004));
  DELETE FROM account_policy.application_attempts WHERE decision_revision IN
    (SELECT revision FROM account_policy.decision_revisions WHERE principal_key=subject_key);
  DELETE FROM account_policy.decision_revisions WHERE principal_key=subject_key;
  DELETE FROM account_policy.evidence_events WHERE principal_key=subject_key;
  DELETE FROM account_policy.entitlement_revisions WHERE principal_key=subject_key;
END $$;
REVOKE ALL ON FUNCTION account_policy.erase_principal(text) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION account_policy.erase_principal(text) TO lewo_account_policy_runtime;

ALTER SCHEMA account_policy OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.beta_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.documents OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.evidence_events OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.entitlement_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.decision_revisions OWNER TO lewo_account_policy_migration;
ALTER TABLE account_policy.application_attempts OWNER TO lewo_account_policy_migration;
ALTER FUNCTION account_policy.erase_principal(text) OWNER TO lewo_account_policy_migration;
