-- knowledge L0 retention (018 / T059, FR-016, ADR 0003 section 7).
--
-- The runtime role lewo_knowledge only reads L0 (6004, feature ADR 0001), but the
-- retention worker runs as that role. This table-owner SECURITY DEFINER function deletes
-- nothing except L0 rows of a superseded version past its delete_after, so the runtime
-- needs no write grant on L0. L1 needs no function: 6004 grants its deletion.

-- Deletes at most p_limit L0 rows of one expired version and returns their number. The
-- version becomes 'deleted' when no row is left; its row stays, because L1 references it.
CREATE FUNCTION knowledge.delete_expired_l0(p_limit integer)
RETURNS bigint
LANGUAGE plpgsql
SECURITY DEFINER
SET search_path TO pg_catalog, pg_temp
AS $$
DECLARE
    expired_id uuid;
    removed bigint;
    translations bigint;
BEGIN
    IF p_limit IS NULL OR p_limit <= 0 THEN
        RAISE EXCEPTION 'invalid retention batch' USING ERRCODE = '22023';
    END IF;

    SELECT source_version_id
      INTO expired_id
      FROM knowledge.source_versions
     WHERE status = 'superseded'
       AND delete_after <= now()
     ORDER BY delete_after, source_version_id
     LIMIT 1
       FOR UPDATE SKIP LOCKED;
    IF NOT FOUND THEN
        RETURN 0;
    END IF;

    DELETE FROM knowledge.l0_entry_senses
     WHERE ctid = ANY (ARRAY(
        SELECT ctid FROM knowledge.l0_entry_senses
         WHERE source_version_id = expired_id
         LIMIT p_limit));
    GET DIAGNOSTICS removed = ROW_COUNT;

    DELETE FROM knowledge.l0_translations
     WHERE ctid = ANY (ARRAY(
        SELECT ctid FROM knowledge.l0_translations
         WHERE source_version_id = expired_id
         LIMIT p_limit - removed));
    GET DIAGNOSTICS translations = ROW_COUNT;
    removed := removed + translations;

    IF removed < p_limit THEN
        UPDATE knowledge.source_versions
           SET status = 'deleted'
         WHERE source_version_id = expired_id;
    END IF;
    RETURN removed;
END;
$$;

REVOKE ALL ON FUNCTION knowledge.delete_expired_l0(integer) FROM PUBLIC;
GRANT EXECUTE ON FUNCTION knowledge.delete_expired_l0(integer) TO lewo_knowledge;
