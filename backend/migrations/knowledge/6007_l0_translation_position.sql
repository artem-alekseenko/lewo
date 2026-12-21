-- Position of a translation in its source entry (018, FR-002, FR-004).
--
-- The source lists the usual translation first. Lookup keeps that order, so the
-- preselected translation is the first listed one and not the first by alphabet. Table
-- grants of 6004 and the retention function of 6005 cover the new column.

ALTER TABLE knowledge.l0_translations
    ADD COLUMN position integer NOT NULL DEFAULT 0,
    ADD CONSTRAINT l0_translations_position_chk CHECK (position >= 0);
