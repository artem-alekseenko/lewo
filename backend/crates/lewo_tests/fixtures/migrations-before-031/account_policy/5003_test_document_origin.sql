-- Feature 006 / T002. Replace only the documents source check.
-- Existing production-origin rows stay valid. No document rows are written.
-- Schema allowance is not registry acceptance.

DO $$
DECLARE
    constraint_name text;
    constraint_count integer;
BEGIN
    SELECT count(*)
      INTO constraint_count
      FROM pg_constraint AS constraint_row
      JOIN pg_class AS relation ON relation.oid = constraint_row.conrelid
      JOIN pg_namespace AS schema_row ON schema_row.oid = relation.relnamespace
     WHERE schema_row.nspname = 'account_policy'
       AND relation.relname = 'documents'
       AND constraint_row.contype = 'c'
       AND pg_get_constraintdef(constraint_row.oid) LIKE '%https://lewo[.]app/legal/%'
       AND pg_get_constraintdef(constraint_row.oid) NOT LIKE '%https://test[.]lewo[.]app/legal/%';

    IF constraint_count IS DISTINCT FROM 1 THEN
        RAISE EXCEPTION 'account_policy documents source check is absent or ambiguous'
            USING ERRCODE = '23514';
    END IF;

    SELECT constraint_row.conname
      INTO constraint_name
      FROM pg_constraint AS constraint_row
      JOIN pg_class AS relation ON relation.oid = constraint_row.conrelid
      JOIN pg_namespace AS schema_row ON schema_row.oid = relation.relnamespace
     WHERE schema_row.nspname = 'account_policy'
       AND relation.relname = 'documents'
       AND constraint_row.contype = 'c'
       AND pg_get_constraintdef(constraint_row.oid) LIKE '%https://lewo[.]app/legal/%'
       AND pg_get_constraintdef(constraint_row.oid) NOT LIKE '%https://test[.]lewo[.]app/legal/%';

    EXECUTE format(
        'ALTER TABLE account_policy.documents DROP CONSTRAINT %I',
        constraint_name
    );
END
$$;

ALTER TABLE account_policy.documents
    ADD CONSTRAINT documents_source_origin_check
    CHECK (
        source ~ '^https://lewo[.]app/legal/[a-zA-Z0-9/_.-]+$'
        OR source ~ '^https://test[.]lewo[.]app/legal/[a-zA-Z0-9/_.-]+$'
    );
