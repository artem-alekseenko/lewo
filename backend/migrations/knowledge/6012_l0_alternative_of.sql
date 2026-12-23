-- Full word of an alternative form of an English entry sense (025, FR-001).
--
-- The source marks senses such as a clipping or an alternative spelling with the word
-- they stand for. Lookup uses it to translate through the full word. Nullable and not
-- backfilled: rows fill it on the next import. Table grants of 6004 and the retention
-- function of 6005 cover the new column.

ALTER TABLE knowledge.l0_entry_senses
    ADD COLUMN alternative_of text NULL,
    ADD CONSTRAINT l0_entry_senses_alternative_of_len_chk CHECK (
        alternative_of IS NULL OR char_length(alternative_of) BETWEEN 1 AND 512
    );
