# Data Model: Current State Baseline

No table, column or domain field changes.

## Initial migrations

| New file under `backend/migrations/` | Replaces |
|---|---|
| `identity_access/1001_identity_access.sql` | 1001, 1002 |
| `language_profile/2001_language_profile.sql` | 2001 to 2003 |
| `onboarding/3001_onboarding.sql` | 3001 to 3008 |
| `_roles/4001_roles.sql` | 4001 to 4012 |
| `account_policy/5001_account_policy.sql` | 5001 to 5003 |
| `knowledge/6001_knowledge.sql` | 6001 to 6014 |
| `learning/7001_learning.sql` | 7001, 7002 |

Preconditions on empty tables and drift checks of seeds go, because the tables are created in the same file. Allowed differences are
those of FR-007.

## Coverage table

One file per old specification: `coverage/<number>.md`, for example `coverage/018.md`, with one Markdown table.

| Column | Rule |
|---|---|
| `Old` | Identifier as in the old specification; `ADR-0001` for an ADR; `S-01` and on for a statement without an identifier |
| `State` | `kept`, `replaced` or `not valid` |
| `New` | For `kept` and `replaced`: identifier in `docs/specification/`. For `not valid`: the reason |
| `Evidence` | For `kept` and `replaced`: a repository path, with `::` and a test name where a test proves it |

`coverage/complete.txt` lists the numbers whose tables must be complete. A difference between the old text and the code goes to
`coverage/differences.md` with both facts, a proposal and an empty field for the answer of the owner.

## Current specification

`docs/specification/` holds `README.md` and one file per module. An identifier is `<MODULE>-<number>`: `IDA`, `POL`, `LPR`, `ONB`, `KNO`, `LRN`,
`WEB`, `OPS` and `DEV`. A requirement states one checkable rule. Behaviour that is not built is listed only under "Not built" in `README.md`.
