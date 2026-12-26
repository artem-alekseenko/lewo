-- Account-deletion least-privilege grants (Phase 22 / T261).
--
-- The onboarding runtime capability may delete owner-owned personal-data rows,
-- including `screen_document_resolutions` so copied `account_binding_id` disappears
-- with the resolution. Dependent event/fact/exposure/completion/session/assignment
-- rows are also deletable because resolution FKs are ON DELETE RESTRICT. Audit facts
-- stay append-only aside from unlinking `product_user_id`. Binding columns stay
-- non-rewritable for reassignment: deletion removes the row instead of updating
-- `account_binding_id`. Feature/experiment configuration and analysis snapshots are
-- not owner personal data and remain non-deletable here.

GRANT DELETE
    ON onboarding.onboarding_sessions
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.screen_document_resolutions
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.experiment_assignments
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.onboarding_event_ingestions
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.onboarding_product_facts
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.counted_exposures
    TO lewo_onboarding;

GRANT DELETE
    ON onboarding.profile_completion_projections
    TO lewo_onboarding;

GRANT UPDATE (product_user_id)
    ON onboarding.onboarding_audit_records
    TO lewo_onboarding;
