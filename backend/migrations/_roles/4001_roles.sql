-- Capability roles and least-privilege grants for identity_access, language_profile and
-- onboarding, and the language catalogue publisher (ADR-0002).
-- Version band 4xxx runs after 1xxx identity_access, 2xxx language_profile and 3xxx
-- onboarding, so every table, column and function named here already exists.
--
-- Only NOLOGIN capability roles are created. Deployment and tests create the LOGIN members,
-- their CONNECT grants and credentials outside reviewed SQL. The migration owner
-- (CURRENT_USER at apply time) owns the schemas; capability roles never own schemas or
-- relations.
--
-- search_path: ALTER ROLE ... SET search_path on the capability roles is defense in depth
-- only. LOGIN members do not inherit it; the effective search_path of application sessions
-- comes from the schema-scoped pool after_connect statements.
--
-- Privilege policy: every grant is explicit, per table, per verb and, for UPDATE, per
-- column. There is no GRANT ALL ON ALL TABLES and no ALTER DEFAULT PRIVILEGES that grants
-- CRUD on future tables: a new table needs its grants added here. The schemas own no
-- sequences (all keys are application-supplied), so no sequence privileges are granted.
--
-- Retention and account deletion: application SQL supplies the owner or time predicates
-- and a bounded LIMIT. Tombstones of language_profile operations stay insert-only, product
-- users and policy principals stay non-deletable, audit facts stay append-only apart from
-- unlinking product_user_id, and binding columns are never rewritten for reassignment
-- (onboarding finalization writes account_binding_id once, in the draft-to-issued UPDATE).

DO $$
BEGIN
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_identity_access') THEN
        CREATE ROLE lewo_identity_access NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_language_profile') THEN
        CREATE ROLE lewo_language_profile NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;
    IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'lewo_onboarding') THEN
        CREATE ROLE lewo_onboarding NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;
END
$$;

REVOKE CREATE ON SCHEMA public FROM PUBLIC;
REVOKE ALL ON SCHEMA public FROM PUBLIC;

REVOKE CREATE ON SCHEMA identity_access FROM PUBLIC;
REVOKE ALL ON SCHEMA identity_access FROM PUBLIC;
REVOKE CREATE ON SCHEMA language_profile FROM PUBLIC;
REVOKE ALL ON SCHEMA language_profile FROM PUBLIC;
REVOKE CREATE ON SCHEMA onboarding FROM PUBLIC;
REVOKE ALL ON SCHEMA onboarding FROM PUBLIC;

GRANT USAGE ON SCHEMA identity_access TO lewo_identity_access;
GRANT USAGE ON SCHEMA language_profile TO lewo_language_profile;
GRANT USAGE ON SCHEMA onboarding TO lewo_onboarding;

-- identity_access. Account deletion de-identifies principal issuer/subject, drops mapping
-- rows and unlinks audit product_user_id. A tombstone re-arm advances only blocked_until;
-- created_at stays the physical creation time. Retention deletes elapsed tombstones and
-- audit facts past the security-audit horizon.
GRANT SELECT, INSERT ON identity_access.policy_principals TO lewo_identity_access;
GRANT UPDATE (source_version, updated_at, issuer, subject)
    ON identity_access.policy_principals TO lewo_identity_access;
GRANT SELECT, INSERT ON identity_access.account_policy_states TO lewo_identity_access;
GRANT UPDATE (
    lifecycle_status,
    product_access,
    required_consent,
    adult_experiment_eligibility,
    adult_evidence_kind,
    adult_evidence_version,
    policy_version,
    decided_at,
    valid_until,
    updated_at
) ON identity_access.account_policy_states TO lewo_identity_access;
GRANT SELECT, INSERT ON identity_access.product_users TO lewo_identity_access;
GRANT SELECT, INSERT, DELETE
    ON identity_access.external_identity_mappings TO lewo_identity_access;
GRANT SELECT, INSERT, DELETE
    ON identity_access.deleted_identity_tombstones TO lewo_identity_access;
GRANT UPDATE (blocked_until)
    ON identity_access.deleted_identity_tombstones TO lewo_identity_access;
GRANT SELECT, INSERT, DELETE
    ON identity_access.identity_audit_records TO lewo_identity_access;
GRANT UPDATE (product_user_id)
    ON identity_access.identity_audit_records TO lewo_identity_access;

-- language_profile. Catalogue and option revisions are read-only for the runtime role;
-- the catalogue publisher below populates them. Account deletion removes the profile head,
-- LanguageSet history, outbox rows and full operations; retention compacts operations into
-- insert-only non-reuse tombstones and deletes audit facts past the 365-day horizon.
GRANT SELECT ON language_profile.language_catalogue_versions TO lewo_language_profile;
GRANT SELECT ON language_profile.language_option_revisions TO lewo_language_profile;
GRANT SELECT, INSERT, DELETE ON language_profile.language_profiles TO lewo_language_profile;
GRANT UPDATE (active_language_set_id, active_version, updated_at)
    ON language_profile.language_profiles TO lewo_language_profile;
GRANT SELECT, INSERT, DELETE ON language_profile.language_sets TO lewo_language_profile;
GRANT SELECT, INSERT ON language_profile.language_set_targets TO lewo_language_profile;
GRANT SELECT, INSERT, DELETE ON language_profile.profile_operations TO lewo_language_profile;
GRANT UPDATE (
    canonical_payload_hmac,
    payload_hmac_key_id,
    hash_rule_version,
    observed_version,
    state,
    result_kind,
    error_code,
    resulting_language_set_id,
    resulting_version,
    current_version,
    result_details,
    result_contract_major,
    completed_at
) ON language_profile.profile_operations TO lewo_language_profile;
GRANT SELECT, INSERT ON language_profile.operation_nonreuse_tombstones TO lewo_language_profile;
GRANT SELECT, INSERT, DELETE ON language_profile.profile_outbox TO lewo_language_profile;
GRANT UPDATE (available_at, attempt_count, processed_at, last_error_code)
    ON language_profile.profile_outbox TO lewo_language_profile;
GRANT SELECT, INSERT, DELETE
    ON language_profile.profile_audit_records TO lewo_language_profile;
GRANT UPDATE (product_user_id)
    ON language_profile.profile_audit_records TO lewo_language_profile;

-- onboarding. Feature and experiment configuration are read-only and non-deletable; the
-- runtime role may stop experiment delivery only through the closed stop function. Account
-- deletion removes owner rows (resolution FKs are ON DELETE RESTRICT, so dependent rows are
-- deletable too); retention deletes 90-day analytics rows, audit facts past the horizon and
-- expired analysis snapshots.
GRANT SELECT ON onboarding.onboarding_feature_configurations TO lewo_onboarding;
GRANT SELECT ON onboarding.experiment_configurations TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.onboarding_sessions TO lewo_onboarding;
GRANT UPDATE (status, completed_at, last_exit_at)
    ON onboarding.onboarding_sessions TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.screen_document_resolutions TO lewo_onboarding;
GRANT UPDATE (
    resolution_state,
    failure_reason,
    schema_version,
    document_version,
    catalogue_version,
    presentation_locale,
    direction,
    required_component_manifest,
    document_digest,
    assignment_id,
    experiment_version,
    variant,
    issued_at,
    expires_at,
    timing_anchor_id,
    timing_anchor_key_id,
    timing_anchor_at,
    account_binding_id
) ON onboarding.screen_document_resolutions TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.experiment_assignments TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.onboarding_event_ingestions TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.onboarding_product_facts TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.counted_exposures TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.profile_completion_projections TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.onboarding_audit_records TO lewo_onboarding;
GRANT UPDATE (product_user_id)
    ON onboarding.onboarding_audit_records TO lewo_onboarding;
GRANT SELECT, INSERT, DELETE ON onboarding.experiment_analysis_snapshots TO lewo_onboarding;
GRANT EXECUTE ON FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
    TO lewo_onboarding;

-- Never let default privileges hand out CRUD on tables created later.
ALTER DEFAULT PRIVILEGES REVOKE ALL ON TABLES FROM PUBLIC;

ALTER ROLE lewo_identity_access SET search_path TO identity_access, pg_catalog;
ALTER ROLE lewo_language_profile SET search_path TO language_profile, pg_catalog;
ALTER ROLE lewo_onboarding SET search_path TO onboarding, pg_catalog;

-- Explicit denials of cross-schema privileges (defense in depth).
REVOKE ALL ON SCHEMA language_profile FROM lewo_identity_access;
REVOKE ALL ON SCHEMA onboarding FROM lewo_identity_access;
REVOKE ALL ON SCHEMA identity_access FROM lewo_language_profile;
REVOKE ALL ON SCHEMA onboarding FROM lewo_language_profile;
REVOKE ALL ON SCHEMA identity_access FROM lewo_onboarding;
REVOKE ALL ON SCHEMA language_profile FROM lewo_onboarding;

REVOKE ALL ON ALL TABLES IN SCHEMA language_profile FROM lewo_identity_access;
REVOKE ALL ON ALL TABLES IN SCHEMA onboarding FROM lewo_identity_access;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access FROM lewo_language_profile;
REVOKE ALL ON ALL TABLES IN SCHEMA onboarding FROM lewo_language_profile;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access FROM lewo_onboarding;
REVOKE ALL ON ALL TABLES IN SCHEMA language_profile FROM lewo_onboarding;

-- Language catalogue publisher. Roles are shared by the whole server, so a role that
-- already exists must not carry unsafe attributes, memberships or ownership.
DO $$
DECLARE
    publisher_oid oid;
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE rolname = 'lewo_catalogue_publisher'
    ) THEN
        CREATE ROLE lewo_catalogue_publisher NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;

    SELECT oid
      INTO publisher_oid
      FROM pg_catalog.pg_roles
     WHERE rolname = 'lewo_catalogue_publisher';

    IF EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE oid = publisher_oid
           AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                OR rolreplication OR rolbypassrls)
    ) THEN
        RAISE EXCEPTION
            'lewo_catalogue_publisher has unsafe role attributes';
    END IF;

    IF EXISTS (
        SELECT 1
          FROM pg_catalog.pg_auth_members
         WHERE member = publisher_oid
    ) THEN
        RAISE EXCEPTION
            'lewo_catalogue_publisher must not inherit another role';
    END IF;

    IF EXISTS (
        SELECT 1 FROM pg_catalog.pg_namespace WHERE nspowner = publisher_oid
        UNION ALL
        SELECT 1 FROM pg_catalog.pg_class WHERE relowner = publisher_oid
    ) THEN
        RAISE EXCEPTION
            'lewo_catalogue_publisher must not own schemas or relations';
    END IF;
END
$$;

-- The publisher starts from explicit denial, then may inspect catalogue history, insert
-- one complete draft and perform only the two version-state updates of publication.
REVOKE ALL ON SCHEMA public FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA identity_access FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA language_profile FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA onboarding FROM lewo_catalogue_publisher;

REVOKE ALL ON ALL TABLES IN SCHEMA identity_access FROM lewo_catalogue_publisher;
REVOKE ALL ON ALL TABLES IN SCHEMA language_profile FROM lewo_catalogue_publisher;
REVOKE ALL ON ALL TABLES IN SCHEMA onboarding FROM lewo_catalogue_publisher;

GRANT USAGE ON SCHEMA language_profile TO lewo_catalogue_publisher;
GRANT SELECT, INSERT
    ON language_profile.language_catalogue_versions TO lewo_catalogue_publisher;
GRANT UPDATE (status, published_at)
    ON language_profile.language_catalogue_versions TO lewo_catalogue_publisher;
GRANT SELECT, INSERT
    ON language_profile.language_option_revisions TO lewo_catalogue_publisher;

ALTER ROLE lewo_catalogue_publisher
    SET search_path TO language_profile, pg_catalog;

-- Migration ledger: no capability role may write it. The identity_access role may read it,
-- because the production /ready probe compares applied versions through that pool and
-- fails closed without a matching ledger.
REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_identity_access;
REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_language_profile;
REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_onboarding;
REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_catalogue_publisher;
GRANT USAGE ON SCHEMA public TO lewo_identity_access;
GRANT SELECT ON TABLE public._sqlx_migrations TO lewo_identity_access;
-- Guard against direct grants that already exist on a pre-created role: the identity
-- role may only look up and read the ledger, never create objects in public or write it.
REVOKE CREATE ON SCHEMA public FROM lewo_identity_access;
REVOKE INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER
    ON TABLE public._sqlx_migrations FROM lewo_identity_access;

-- No runtime role may open session-local temporary objects in this database, and the
-- publisher capability holds no database-level privilege at all.
DO $$
BEGIN
    EXECUTE pg_catalog.format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC',
        pg_catalog.current_database());
    EXECUTE pg_catalog.format('REVOKE ALL ON DATABASE %I FROM lewo_catalogue_publisher',
        pg_catalog.current_database());
END
$$;
