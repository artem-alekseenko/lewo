-- Account-deletion least-privilege grants (Phase 22 / T257).
--
-- The language_profile runtime capability may delete the profile head (clearing
-- `account_binding_id` with that row), delete LanguageSet history, and delete owner
-- outbox rows. Full operations already permit DELETE so copied binding can compact
-- away with the full row. Audit facts stay append-only aside from unlinking
-- `product_user_id`. Operation non-reuse tombstones remain insert-only so binding-free
-- FR-OFF-011 integrity state is retained; they are never deleted here. Binding columns
-- stay non-updatable so deletion cannot rewrite or reassign a stored binding.

GRANT DELETE
    ON language_profile.language_profiles
    TO lewo_language_profile;

GRANT DELETE
    ON language_profile.language_sets
    TO lewo_language_profile;

GRANT DELETE
    ON language_profile.profile_outbox
    TO lewo_language_profile;

GRANT UPDATE (product_user_id)
    ON language_profile.profile_audit_records
    TO lewo_language_profile;
