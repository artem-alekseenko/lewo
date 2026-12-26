-- Copied AccountBindingId on screen resolutions (T119 / ADR-0007).
--
-- This migration has no backfill path. Onboarding must not read private
-- language_profile tables, an old issued resolution cannot safely receive an
-- authoritative binding, and the feature is unpublished. SQLx applies this
-- simple migration in one transaction, so the empty-table precondition runs
-- before ALTER TABLE becomes visible. Binding is never generated here.

DO $$
BEGIN
    IF EXISTS (SELECT 1 FROM onboarding.screen_document_resolutions) THEN
        RAISE EXCEPTION USING
            ERRCODE = 'check_violation',
            MESSAGE = 'account binding migration requires empty screen_document_resolutions';
    END IF;
END
$$;

ALTER TABLE onboarding.screen_document_resolutions
    ADD COLUMN account_binding_id uuid;

ALTER TABLE onboarding.screen_document_resolutions
    ADD CONSTRAINT screen_document_resolutions_account_binding_state_chk CHECK (
        (
            resolution_state IN ('draft', 'compatibility_unavailable')
            AND account_binding_id IS NULL
        )
        OR (
            resolution_state = 'issued'
            AND account_binding_id IS NOT NULL
        )
    );

-- Terminal rows freeze the copied binding with the rest of the issued or
-- compatibility result. Draft may still set binding in the same UPDATE that
-- transitions to issued; compatibility failure never stores a binding.
CREATE OR REPLACE FUNCTION onboarding.enforce_screen_document_resolution_immutability()
RETURNS trigger
LANGUAGE plpgsql
AS $$
BEGIN
    IF NEW.document_id <> OLD.document_id
        OR NEW.onboarding_session_id <> OLD.onboarding_session_id
        OR NEW.product_user_id <> OLD.product_user_id
        OR NEW.operation_id <> OLD.operation_id
        OR NEW.correlation_id <> OLD.correlation_id
        OR NEW.capabilities_digest <> OLD.capabilities_digest
        OR NEW.capability_rule_version <> OLD.capability_rule_version
        OR NEW.created_at <> OLD.created_at
    THEN
        RAISE EXCEPTION
            'screen_document_resolutions identity fields are immutable (document_id %)',
            OLD.document_id;
    END IF;

    IF OLD.resolution_state IN ('issued', 'compatibility_unavailable') THEN
        IF NEW.resolution_state <> OLD.resolution_state THEN
            RAISE EXCEPTION
                'terminal resolution_state cannot change (document_id %)',
                OLD.document_id;
        END IF;

        IF NEW.failure_reason IS DISTINCT FROM OLD.failure_reason
            OR NEW.schema_version IS DISTINCT FROM OLD.schema_version
            OR NEW.document_version IS DISTINCT FROM OLD.document_version
            OR NEW.catalogue_version IS DISTINCT FROM OLD.catalogue_version
            OR NEW.presentation_locale IS DISTINCT FROM OLD.presentation_locale
            OR NEW.direction IS DISTINCT FROM OLD.direction
            OR NEW.required_component_manifest IS DISTINCT FROM OLD.required_component_manifest
            OR NEW.document_digest IS DISTINCT FROM OLD.document_digest
            OR NEW.assignment_id IS DISTINCT FROM OLD.assignment_id
            OR NEW.experiment_version IS DISTINCT FROM OLD.experiment_version
            OR NEW.variant IS DISTINCT FROM OLD.variant
            OR NEW.issued_at IS DISTINCT FROM OLD.issued_at
            OR NEW.expires_at IS DISTINCT FROM OLD.expires_at
            OR NEW.timing_anchor_id IS DISTINCT FROM OLD.timing_anchor_id
            OR NEW.timing_anchor_key_id IS DISTINCT FROM OLD.timing_anchor_key_id
            OR NEW.timing_anchor_at IS DISTINCT FROM OLD.timing_anchor_at
            OR NEW.account_binding_id IS DISTINCT FROM OLD.account_binding_id
        THEN
            RAISE EXCEPTION
                'terminal screen_document_resolutions rows are immutable (document_id %)',
                OLD.document_id;
        END IF;
    END IF;

    RETURN NEW;
END;
$$;
