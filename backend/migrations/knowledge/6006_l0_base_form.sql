-- Base form of an inflected English entry sense (018, FR-002, research R2).
--
-- The source marks senses such as "plural of thing" with the word they inflect. Lookup
-- uses it when the typed form has no translation of its own. Table grants of 6004 and
-- the retention function of 6005 cover the new column.

ALTER TABLE knowledge.l0_entry_senses
    ADD COLUMN base_form text NULL,
    ADD CONSTRAINT l0_entry_senses_base_form_len_chk CHECK (
        base_form IS NULL OR char_length(base_form) BETWEEN 1 AND 512
    );
