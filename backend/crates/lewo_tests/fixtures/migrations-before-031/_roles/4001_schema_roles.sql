-- Schema capability roles and least-privilege grants (Phase 7 / T050)
-- Version band: 4xxx after 1xxx identity_access, 2xxx language_profile, 3xxx onboarding.
-- Filename uses 4001 for globally unique SQLx ledger ordering.
-- Does not create production LOGIN credentials; deployment/test LOGIN membership is external.
--
-- search_path (defense-in-depth vs runtime sessions):
--   ALTER ROLE ... SET search_path on NOLOGIN capability roles below is
--   defense-in-depth only. LOGIN deployment members do NOT inherit those role
--   defaults as their session search_path automatically.
--   Effective runtime search_path for application connections comes from Phase 6
--   schema-scoped pool after_connect fixed statements — not from capability
--   role settings alone. Do not treat capability search_path as sufficient
--   for member sessions.
--
-- Naming scheme (ADR-0002 does not fix login names):
--   NOLOGIN capability roles: lewo_identity_access, lewo_language_profile, lewo_onboarding
-- Deployment/test LOGIN roles receive membership in these capabilities.
-- No passwords or connection credentials are stored here.
--
-- Migration owner is the role that owns the schemas (CURRENT_USER at apply time).
-- Runtime capability roles are never schema owners.
--
-- Privilege policy: every grant below is an explicit, per-table, per-verb
-- grant driven by what each capability actually needs (least privilege).
-- There is intentionally no "GRANT ALL ON ALL TABLES IN SCHEMA ..." and no
-- ALTER DEFAULT PRIVILEGES that grants CRUD on tables created in the future
-- -- adding a table requires adding its grants here explicitly. None of the
-- schemas currently own sequences (all keys are application-supplied
-- uuid/bigint/integer values), so no sequence privileges are granted either.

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

-- identity_access: explicit per-table grants for lewo_identity_access.
GRANT SELECT, INSERT ON identity_access.policy_principals TO lewo_identity_access;
GRANT UPDATE (source_version, updated_at)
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
GRANT SELECT, INSERT ON identity_access.external_identity_mappings TO lewo_identity_access;
GRANT SELECT, INSERT ON identity_access.deleted_identity_tombstones TO lewo_identity_access;
GRANT SELECT, INSERT ON identity_access.identity_audit_records TO lewo_identity_access;

-- language_profile: explicit per-table grants for lewo_language_profile.
-- Catalogue and option revisions are read-only from the runtime role's
-- perspective; they are populated by a separate publishing process.
GRANT SELECT ON language_profile.language_catalogue_versions TO lewo_language_profile;
GRANT SELECT ON language_profile.language_option_revisions TO lewo_language_profile;
GRANT SELECT, INSERT ON language_profile.language_profiles TO lewo_language_profile;
GRANT UPDATE (active_language_set_id, active_version, updated_at)
    ON language_profile.language_profiles TO lewo_language_profile;
GRANT SELECT, INSERT ON language_profile.language_sets TO lewo_language_profile;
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
GRANT SELECT, INSERT ON language_profile.profile_outbox TO lewo_language_profile;
GRANT UPDATE (available_at, attempt_count, processed_at, last_error_code)
    ON language_profile.profile_outbox TO lewo_language_profile;
GRANT SELECT, INSERT ON language_profile.profile_audit_records TO lewo_language_profile;

-- onboarding: explicit per-table grants for lewo_onboarding.
GRANT SELECT ON onboarding.onboarding_feature_configurations TO lewo_onboarding;
GRANT SELECT ON onboarding.experiment_configurations TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.onboarding_sessions TO lewo_onboarding;
GRANT UPDATE (status, completed_at, last_exit_at)
    ON onboarding.onboarding_sessions TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.screen_document_resolutions TO lewo_onboarding;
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
    timing_anchor_at
) ON onboarding.screen_document_resolutions TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.experiment_assignments TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.onboarding_event_ingestions TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.onboarding_product_facts TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.counted_exposures TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.profile_completion_projections TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.onboarding_audit_records TO lewo_onboarding;
GRANT SELECT, INSERT ON onboarding.experiment_analysis_snapshots TO lewo_onboarding;

-- Belt-and-suspenders: never let default privileges hand out CRUD on tables
-- created after this migration runs. Adding a table always requires an
-- explicit GRANT above; nothing is inherited implicitly.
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

-- Migration ledger must not be writable by runtime capability roles.
DO $$
BEGIN
    IF to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_identity_access';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_language_profile';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_onboarding';
    END IF;
END
$$;

-- No runtime role may open session-local temporary objects in this database.
DO $$
BEGIN
    EXECUTE format('REVOKE TEMPORARY ON DATABASE %I FROM PUBLIC', current_database());
END
$$;
