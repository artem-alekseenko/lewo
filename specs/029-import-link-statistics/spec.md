# Feature Specification: Planner Statistics for the Link Checks of an Import

**Created**: 2026-12-25

**Status**: Follow-up of [027](../027-spelling-variants/spec.md). The owner approved direct implementation without Temporal on 2026-12-25

## Problem

On the test stand the import under `wiktextract-mapping/5` did not finish: after 7 minutes of loading, the check of translated 025 targets
(027 FR-009) ran for 24 minutes until it was stopped. The transaction rolled back and the active version stayed.

PostgreSQL planned the query on statistics that did not know the version being imported. It expected one row for it and read all rows of the
version for each word. This happens only when the database already holds another version. The acceptance run of 027 imported into empty databases
and missed it. The hang was reproduced locally on a database with one earlier version.

## Requirements

- **FR-001**: An import that holds rows with a spelling candidate MUST refresh the planner statistics of `l0_entry_senses` and `l0_translations`
  once, in its own transaction, after all other rows are stored and before the first check of a target. Activation does the same (021 FR-005).
- **FR-002**: Without the right `MAINTAIN` on one of the tables the import MUST stop with the error that activation uses and leave no version.
  PostgreSQL would otherwise only warn and skip the table.
- **FR-003**: Stored rows, links and counters MUST NOT change.

## Acceptance

- **AC-001**: An import with spelling candidates sets `last_analyze` of both tables.
- **AC-002**: Without `MAINTAIN` the import fails with the named error and no version exists.
- **SC-001**: On a database with an active earlier version the import of the pinned file under rule 5 takes at most 10% longer than under rule 4 on
  the same start state, with at most 50 MB more peak memory (027 SC-004), and gives the same links and counters as into an empty database.

No migration, contract, privilege or lookup change. The role holds `MAINTAIN` since migration 6010.
