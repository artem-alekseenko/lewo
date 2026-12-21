-- learning capability role and per-table grants (018 / T009)
-- Runs after 7001 creates every learning table. lewo_learning is a cluster-wide NOLOGIN
-- capability; LOGIN membership and credentials stay outside reviewed SQL. The migration
-- owner keeps table ownership (data-model.md: CRUD on its own tables, with deletion and
-- retention privileges as in the existing modules, see _roles 4007 and 4010).
--
-- Every grant is explicit, per table and per verb. There is no schema-wide grant and no
-- default privilege, so a new learning table needs its own grants here or later.
-- lewo_learning holds nothing in schema knowledge: learning reaches knowledge only
-- through the Rust port and the outbox (ADR 0002, research R8).

DO $$
BEGIN
    IF NOT EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE rolname = 'lewo_learning'
    ) THEN
        CREATE ROLE lewo_learning NOLOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE
            NOREPLICATION NOBYPASSRLS;
    END IF;

    IF EXISTS (
        SELECT 1
          FROM pg_catalog.pg_roles
         WHERE rolname = 'lewo_learning'
           AND (rolcanlogin OR rolsuper OR rolcreatedb OR rolcreaterole
                OR rolreplication OR rolbypassrls)
    ) THEN
        RAISE EXCEPTION 'lewo_learning has unsafe role attributes';
    END IF;
END
$$;

REVOKE ALL ON SCHEMA learning FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA learning FROM PUBLIC;
GRANT USAGE ON SCHEMA learning TO lewo_learning;

-- Units are immutable; delete removes the unit and cascades to its selections.
GRANT SELECT, INSERT, DELETE ON learning.learning_units TO lewo_learning;
-- confirm adds a selection; deletion removes them with the unit.
GRANT SELECT, INSERT, DELETE ON learning.unit_selections TO lewo_learning;
-- Operations are written once with their result; expired rows and deleted accounts
-- remove them.
GRANT SELECT, INSERT, DELETE ON learning.vocabulary_operations TO lewo_learning;
-- Audit is append-only apart from unlinking the owner on deletion and time retention.
GRANT SELECT, INSERT, DELETE ON learning.learning_audit_records TO lewo_learning;
GRANT UPDATE (product_user_id) ON learning.learning_audit_records TO lewo_learning;
-- Outbox: the worker updates delivery state and compacts processed rows.
GRANT SELECT, INSERT, DELETE ON learning.learning_outbox TO lewo_learning;
GRANT UPDATE (available_at, attempt_count, processed_at, last_error_code)
    ON learning.learning_outbox TO lewo_learning;

ALTER ROLE lewo_learning SET search_path TO learning, pg_catalog;

-- Cross-schema isolation: no other capability shares learning SQL, and lewo_learning
-- holds nothing in the other schemas, knowledge included, even when the role pre-exists.
REVOKE ALL ON SCHEMA learning FROM lewo_identity_access, lewo_language_profile,
  lewo_onboarding, lewo_catalogue_publisher, lewo_account_policy_runtime,
  lewo_account_policy_admin, lewo_account_policy_migration, lewo_knowledge,
  lewo_knowledge_import;
REVOKE ALL ON ALL TABLES IN SCHEMA learning FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher,
  lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration,
  lewo_knowledge, lewo_knowledge_import;
REVOKE ALL ON SCHEMA identity_access, language_profile, onboarding, account_policy,
  knowledge FROM lewo_learning;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access, language_profile, onboarding,
  account_policy, knowledge FROM lewo_learning;

DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_learning';
    END IF;
END
$$;
