-- Rule that produced the alternative_of link of an English entry sense (027, FR-005).
--
-- Values name a versioned rule such as alt-of/1, spelling-alt-of/1 or spelling-gloss/1.
-- A rule is only stored together with a link; a link without a rule is a version
-- imported under wiktextract-mapping/4. Nullable and not backfilled: rows fill it on the
-- next import. Table grants of 6004 and the retention function of 6005 cover the column.

ALTER TABLE knowledge.l0_entry_senses
    ADD COLUMN alternative_rule text NULL,
    ADD CONSTRAINT l0_entry_senses_alternative_rule_chk CHECK (
        alternative_rule IS NULL
        OR (char_length(alternative_rule) BETWEEN 1 AND 64 AND alternative_of IS NOT NULL)
    );
