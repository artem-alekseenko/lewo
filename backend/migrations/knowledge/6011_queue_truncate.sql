-- TRUNCATE on the queue units for the import role (022, FR-001).
--
-- `rank` empties knowledge.queue_units with TRUNCATE inside its transaction; the import
-- role does not own the table, so it needs the TRUNCATE privilege. Grant only: no table,
-- column, index or key changes, and no other role or table gains a privilege. Replay is a
-- no-op.
GRANT TRUNCATE ON knowledge.queue_units TO lewo_knowledge_import;
