-- MAINTAIN on the L0 tables for the import role (021, FR-004, research R1).
--
-- Activation analyses both L0 tables before revalidation; the import role does not own
-- them, so it needs MAINTAIN (PostgreSQL 17 and later). Grant only: no table, column,
-- index or key changes, and no other role or table gains a privilege. Replay is a no-op.
GRANT MAINTAIN ON knowledge.l0_entry_senses, knowledge.l0_translations TO lewo_knowledge_import;
