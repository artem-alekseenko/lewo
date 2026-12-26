-- Search keys and derivation marks (020, data-model.md "Changed tables (6008)").
--
-- Only nullable columns and indexes are added. No primary key, unique constraint or
-- existing column changes, and no row is backfilled: rows written by the previous image
-- keep NULL and are found as before. Table grants of 6004 and the retention function of
-- 6005 cover the new columns.

-- L0: the rule 2 key, set only where it differs from lookup_key, and the derivation of a
-- derived form (rule version and the Cyrillic display form), both or neither.
ALTER TABLE knowledge.l0_translations
    ADD COLUMN search_key text NULL,
    ADD COLUMN derivation text NULL,
    ADD COLUMN derived_from text NULL,
    ADD CONSTRAINT l0_translations_search_key_len_chk CHECK (
        search_key IS NULL OR char_length(search_key) BETWEEN 1 AND 512
    ),
    ADD CONSTRAINT l0_translations_derivation_chk CHECK (
        (derivation IS NULL AND derived_from IS NULL)
        OR (
            derivation IS NOT NULL AND derived_from IS NOT NULL
            AND char_length(derivation) BETWEEN 1 AND 64
            AND char_length(derived_from) BETWEEN 1 AND 512
        )
    );

CREATE INDEX l0_translations_search_key_idx
    ON knowledge.l0_translations (source_version_id, lang, search_key)
    WHERE search_key IS NOT NULL;

-- Lexemes: the rule 2 search key; NULL means not computed yet.
ALTER TABLE knowledge.lexemes
    ADD COLUMN search_key text COLLATE "C" NULL,
    ADD CONSTRAINT lexemes_search_key_len_chk CHECK (
        search_key IS NULL OR char_length(search_key) BETWEEN 1 AND 512
    );

CREATE INDEX lexemes_search_key_idx ON knowledge.lexemes (lang, search_key);

CREATE INDEX lexemes_search_key_missing_idx
    ON knowledge.lexemes (lang)
    WHERE search_key IS NULL;

-- Provenance: the derivation of a derived sense, as in L0.
ALTER TABLE knowledge.provenance_entries
    ADD COLUMN derivation text NULL,
    ADD COLUMN derived_from text NULL,
    ADD CONSTRAINT provenance_entries_derivation_chk CHECK (
        (derivation IS NULL AND derived_from IS NULL)
        OR (
            derivation IS NOT NULL AND derived_from IS NOT NULL
            AND char_length(derivation) BETWEEN 1 AND 64
            AND char_length(derived_from) BETWEEN 1 AND 512
        )
    );
