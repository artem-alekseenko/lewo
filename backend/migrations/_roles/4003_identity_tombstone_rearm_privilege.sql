-- Minimal deleted-identity tombstone re-arm privilege correction (Phase 10 / T074).
--
-- `created_at` remains the immutable physical-row creation time. The runtime
-- capability may advance only the authoritative protection boundary.

GRANT UPDATE (blocked_until)
    ON identity_access.deleted_identity_tombstones
    TO lewo_identity_access;
