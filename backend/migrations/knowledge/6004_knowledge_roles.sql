-- knowledge capability roles and per-table grants (018 / T008)
-- Runs after 6001-6003 create every knowledge table. Roles are cluster-wide NOLOGIN
-- capabilities; LOGIN membership and credentials stay outside reviewed SQL (feature
-- ADR 0001 section 2, data-model.md Roles). The migration owner keeps table ownership.
--
--   lewo_knowledge         runtime: read L0; read and write L1, L2, the quota ledger
--                          and sense references.
--   lewo_knowledge_import  operator import: write L0 and source versions; revalidate L2.
--
-- Every grant is explicit, per table and per verb. There is no schema-wide grant and no
-- default privilege, so a new knowledge table needs its own grants here or later.
-- search_path on NOLOGIN roles is defense-in-depth only; runtime pools fix member sessions.

DO $$
DECLARE
    role_name text;
    role_oid oid;
BEGIN
    FOREACH role_name IN ARRAY ARRAY['lewo_knowledge', 'lewo_knowledge_import']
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

REVOKE ALL ON SCHEMA knowledge FROM PUBLIC;
REVOKE ALL ON ALL TABLES IN SCHEMA knowledge FROM PUBLIC;
GRANT USAGE ON SCHEMA knowledge TO lewo_knowledge, lewo_knowledge_import;

-- lewo_knowledge (runtime). L0 is read-only.
GRANT SELECT ON knowledge.source_declarations,
  knowledge.source_versions,
  knowledge.l0_entry_senses,
  knowledge.l0_translations TO lewo_knowledge;
-- L1: lookup records are written by lookups and deleted after 60 days (FR-014).
GRANT SELECT, INSERT, DELETE ON knowledge.lookup_records TO lewo_knowledge;
-- L2: natural-key upserts with provenance (data-model.md Determinism).
GRANT SELECT, INSERT, UPDATE ON knowledge.lexemes,
  knowledge.concepts,
  knowledge.senses,
  knowledge.provenance_entries TO lewo_knowledge;
-- L1q quota ledger: reservation and settlement are conditional updates (research R7).
GRANT SELECT, INSERT, UPDATE ON knowledge.source_quota_ledger TO lewo_knowledge;
-- Sense references from learning outbox events, consumed once per event (research R8).
GRANT SELECT, INSERT, DELETE ON knowledge.sense_references TO lewo_knowledge;
GRANT SELECT, INSERT ON knowledge.inbox_processed_events TO lewo_knowledge;

-- lewo_knowledge_import (operator). Declarations are seeded by migration only.
GRANT SELECT ON knowledge.source_declarations TO lewo_knowledge_import;
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.source_versions TO lewo_knowledge_import;
GRANT SELECT, INSERT, DELETE ON knowledge.l0_entry_senses,
  knowledge.l0_translations TO lewo_knowledge_import;
-- Revalidation (ADR 0003 section 8): move or add provenance, withdraw senses, delete
-- unreferenced withdrawn records. It reads references but never writes them.
GRANT SELECT, INSERT, UPDATE, DELETE ON knowledge.provenance_entries TO lewo_knowledge_import;
GRANT SELECT, UPDATE, DELETE ON knowledge.lexemes,
  knowledge.concepts,
  knowledge.senses TO lewo_knowledge_import;
GRANT SELECT ON knowledge.sense_references TO lewo_knowledge_import;

ALTER ROLE lewo_knowledge SET search_path TO knowledge, pg_catalog;
ALTER ROLE lewo_knowledge_import SET search_path TO knowledge, pg_catalog;

-- Cross-schema isolation: no other module's capability shares knowledge SQL, and the
-- knowledge roles hold nothing in the other schemas, even when the roles pre-exist.
REVOKE ALL ON SCHEMA knowledge FROM lewo_identity_access, lewo_language_profile,
  lewo_onboarding, lewo_catalogue_publisher, lewo_account_policy_runtime,
  lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON ALL TABLES IN SCHEMA knowledge FROM lewo_identity_access,
  lewo_language_profile, lewo_onboarding, lewo_catalogue_publisher,
  lewo_account_policy_runtime, lewo_account_policy_admin, lewo_account_policy_migration;
REVOKE ALL ON SCHEMA identity_access, language_profile, onboarding, account_policy
  FROM lewo_knowledge, lewo_knowledge_import;
REVOKE ALL ON ALL TABLES IN SCHEMA identity_access, language_profile, onboarding,
  account_policy FROM lewo_knowledge, lewo_knowledge_import;

DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_knowledge';
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_knowledge_import';
    END IF;
END
$$;
