-- Least-privileged language catalogue publisher capability (Phase 8 / T058)
--
-- This is a NOLOGIN capability role. Deployment and tests create independent
-- LOGIN members and provide credentials outside reviewed SQL. The ordinary
-- lewo_language_profile runtime role remains read-only for catalogue tables.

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

-- Start from explicit denial, including defense against privileges inherited
-- through PUBLIC or accidentally granted before this reviewed migration.
REVOKE ALL ON SCHEMA public FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA identity_access FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA language_profile FROM lewo_catalogue_publisher;
REVOKE ALL ON SCHEMA onboarding FROM lewo_catalogue_publisher;

REVOKE ALL ON ALL TABLES IN SCHEMA identity_access FROM lewo_catalogue_publisher;
REVOKE ALL ON ALL TABLES IN SCHEMA language_profile FROM lewo_catalogue_publisher;
REVOKE ALL ON ALL TABLES IN SCHEMA onboarding FROM lewo_catalogue_publisher;

-- The publisher may inspect catalogue history, insert one complete draft, and
-- perform only the two version-state updates required for publication.
GRANT USAGE ON SCHEMA language_profile TO lewo_catalogue_publisher;
GRANT SELECT, INSERT
    ON language_profile.language_catalogue_versions TO lewo_catalogue_publisher;
GRANT UPDATE (status, published_at)
    ON language_profile.language_catalogue_versions TO lewo_catalogue_publisher;
GRANT SELECT, INSERT
    ON language_profile.language_option_revisions TO lewo_catalogue_publisher;

-- Capability-role defaults are defense in depth only. The one-shot publisher
-- pool fixes the effective member-session search_path in its after_connect hook.
ALTER ROLE lewo_catalogue_publisher
    SET search_path TO language_profile, pg_catalog;

-- The migration ledger is never part of routine catalogue publication.
DO $$
BEGIN
    IF pg_catalog.to_regclass('public._sqlx_migrations') IS NOT NULL THEN
        EXECUTE 'REVOKE ALL ON TABLE public._sqlx_migrations FROM lewo_catalogue_publisher';
    END IF;
END
$$;

-- A publisher receives no database-level CREATE/TEMPORARY capability. Deployment
-- grants CONNECT to the independent LOGIN member, not to this NOLOGIN capability.
DO $$
BEGIN
    EXECUTE pg_catalog.format(
        'REVOKE ALL ON DATABASE %I FROM lewo_catalogue_publisher',
        pg_catalog.current_database()
    );
END
$$;
