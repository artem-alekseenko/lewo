-- language_profile owning schema (Phase 7 / T048)
-- Version band: 2xxx.

CREATE SCHEMA language_profile;

COMMENT ON SCHEMA language_profile IS
  'Owns catalogue revisions, language sets, profile operations, outbox, and audits.';
