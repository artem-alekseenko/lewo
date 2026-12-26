-- Additive onboarding runtime privilege for protection-regression experiment
-- delivery stop (T177 / FR-EXP-014 / ADR-0002).
--
-- 4001 cannot grant EXECUTE on `stop_language_profile_onboarding_experiment_delivery`:
-- that function is created in onboarding `3007`, after 3006 and before this
-- roles-band grant. The runtime capability may call only this closed stop
-- function; it still has no table UPDATE on `experiment_configurations`.

GRANT EXECUTE ON FUNCTION onboarding.stop_language_profile_onboarding_experiment_delivery()
    TO lewo_onboarding;
