-- Read-only SQLx ledger visibility for production /ready (T275 / T297).
--
-- 4001 revokes ALL on schema public from PUBLIC and revokes ALL on
-- public._sqlx_migrations from runtime capability roles, including SELECT.
-- Final composition probes expected migration versions through the
-- identity_access pool and must fail closed without a matching ledger.
-- This grant is SELECT-only: capability roles still cannot write the ledger.

GRANT USAGE ON SCHEMA public TO lewo_identity_access;
GRANT SELECT ON TABLE public._sqlx_migrations TO lewo_identity_access;

REVOKE CREATE ON SCHEMA public FROM lewo_identity_access;
REVOKE INSERT, UPDATE, DELETE, TRUNCATE, REFERENCES, TRIGGER
    ON TABLE public._sqlx_migrations FROM lewo_identity_access;
