# ADR 0001: Initial schemas replace the applied migrations

**Status**: Proposed. The recreation of the databases was decided by the owner on 2026-12-26; the owner has not reviewed this record

## Context

44 applied migrations describe how the schema was reached. SQLx compares versions and checksums, so an existing database refuses another set.

## Decision

1. Each module gets one initial migration. Applied files are replaced, which is allowed only because both deployed databases are recreated.
2. Data is not carried over. Dictionary data is imported again.
3. The old files stay as a test fixture until the owner accepts the result, and a test compares both results.

## Rejected

- **Keep the data and rewrite the migration ledger by hand.** It keeps retired catalogue rows and needs a manual change of a system table.
- **Keep the 44 files.** It costs nothing at run time, but every reader has to add the steps up to learn the present schema.

## Consequences

An image from before the change does not work with a new database, and the reverse. The way back is the old image with the restored backup.
A later change of the schema is again a new migration on top of the initial files.
