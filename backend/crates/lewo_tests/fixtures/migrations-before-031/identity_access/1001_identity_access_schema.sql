-- identity_access owning schema (Phase 7 / T047)
-- Version band: 1xxx. All objects are schema-qualified.

CREATE SCHEMA identity_access;

COMMENT ON SCHEMA identity_access IS
  'Owns product users, policy principals, mappings, tombstones, and identity audits.';
