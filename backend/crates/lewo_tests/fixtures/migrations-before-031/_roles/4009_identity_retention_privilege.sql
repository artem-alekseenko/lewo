-- Time-based identity retention least-privilege grants (Phase 22 / T263).
--
-- Account deletion (4006) remains owner-scoped and does not expire rows by time.
-- Scheduled cleanup may delete tombstones whose `blocked_until` has elapsed and
-- identity audit facts whose `occurred_at` is past the configured security-audit
-- horizon. Application SQL supplies those predicates and a bounded LIMIT.
-- `product_users` and policy-principal rows stay non-deletable here.

GRANT DELETE
    ON identity_access.deleted_identity_tombstones
    TO lewo_identity_access;

GRANT DELETE
    ON identity_access.identity_audit_records
    TO lewo_identity_access;
