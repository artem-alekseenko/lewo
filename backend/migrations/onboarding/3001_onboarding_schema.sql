-- onboarding owning schema (Phase 7 / T049)
-- Version band: 3xxx.

CREATE SCHEMA onboarding;

COMMENT ON SCHEMA onboarding IS
  'Owns sessions, screen resolutions, experiment/feature config, events, and analytics.';
