-- Drop the declared language list of a source (030, FR-005, ADR 0001 decision 2).
--
-- knowledge.source_declarations.languages holds no data of its own: its one row copies the
-- list of the language catalogue file, and no statement of the current or previous image
-- reads or writes it. The check goes first, then the column; no other column, key, grant
-- or row changes, and every declaration keeps its declaration_version.
-- Way back (spec Migration Requirements, RV-MIG-011): add the column again and fill it
-- from the catalogue file.

ALTER TABLE knowledge.source_declarations
    DROP CONSTRAINT source_declarations_languages_chk,
    DROP COLUMN languages;
