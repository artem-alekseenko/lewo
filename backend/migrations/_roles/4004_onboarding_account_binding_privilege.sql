-- Additive onboarding runtime privilege for copied AccountBindingId (T119 / ADR-0007).
--
-- 4001 cannot name account_binding_id: fail-closed tests apply 4001 before 3003
-- creates the column. Draft→issued finalization writes the binding in the same
-- UPDATE as resolution_state, so the runtime capability needs this column grant.

GRANT UPDATE (account_binding_id)
    ON onboarding.screen_document_resolutions
    TO lewo_onboarding;
