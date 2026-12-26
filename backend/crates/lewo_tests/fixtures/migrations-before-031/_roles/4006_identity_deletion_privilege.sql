-- Account-deletion least-privilege grants (Phase 22 / T253).
--
-- The identity runtime capability may irreversibly de-identify raw principal
-- issuer/subject, drop owner mapping rows, and unlink audit `product_user_id`.
-- Deleted-identity tombstones remain insert-only plus the existing blocked_until
-- re-arm; they are never deleted here. `product_users` stay insert-only so a
-- retained row can exist for referential cleanup. Audit facts stay append-only
-- aside from the personal-link column.

GRANT UPDATE (issuer, subject)
    ON identity_access.policy_principals
    TO lewo_identity_access;

GRANT DELETE
    ON identity_access.external_identity_mappings
    TO lewo_identity_access;

GRANT UPDATE (product_user_id)
    ON identity_access.identity_audit_records
    TO lewo_identity_access;
