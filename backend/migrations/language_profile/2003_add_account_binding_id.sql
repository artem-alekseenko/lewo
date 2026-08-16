-- Stable server-issued account binding (T097 / ADR-0007).
--
-- This migration deliberately has no backfill path. Legacy profile rows cannot be
-- assigned an authoritative binding without changing replay identity, and the binding
-- must never be derived from product_user_id. SQLx applies this simple migration in one
-- transaction, so both preconditions run before either ALTER TABLE becomes visible.

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM language_profile.language_profiles) THEN
        RAISE EXCEPTION USING
            ERRCODE = 'check_violation',
            MESSAGE = 'account binding migration requires empty language_profiles';
    END IF;

    IF EXISTS (SELECT 1 FROM language_profile.profile_operations) THEN
        RAISE EXCEPTION USING
            ERRCODE = 'check_violation',
            MESSAGE = 'account binding migration requires empty profile_operations';
    END IF;
END
$$;

ALTER TABLE language_profile.language_profiles
    ADD COLUMN account_binding_id uuid NOT NULL,
    ADD CONSTRAINT language_profiles_account_binding_id_key
        UNIQUE (account_binding_id);

ALTER TABLE language_profile.profile_operations
    ADD COLUMN account_binding_id uuid NOT NULL;
