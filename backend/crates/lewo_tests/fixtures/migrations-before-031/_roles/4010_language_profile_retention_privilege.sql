-- Time-based language_profile retention least-privilege grants (Phase 22 / T264).
--
-- Account deletion (4007) remains owner-scoped and does not expire rows by time.
-- Scheduled cleanup compact-deletes eligible full `profile_operations` rows (DELETE
-- already granted in 4001) into binding-free `operation_nonreuse_tombstones` (INSERT
-- already granted). Tombstones stay insert-only so FR-OFF-011 non-reuse state is
-- retained while the account is active. Profile security-audit facts may be deleted
-- by `occurred_at` after the configured 365-day horizon. Application SQL supplies
-- those predicates and a bounded LIMIT. Binding columns stay non-updatable.

GRANT DELETE
    ON language_profile.profile_audit_records
    TO lewo_language_profile;
