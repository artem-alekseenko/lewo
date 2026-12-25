# Implementation Plan: Planner Statistics for the Link Checks of an Import

`L0ImportSession` gets `refresh_statistics`. `link_held_rows` calls it once when rows are held. `PgL0ImportSession` checks `MAINTAIN` and runs the
`ANALYZE` of the activation. `ANALYZE` samples the uncommitted rows of its own transaction, so the planner knows the new version.

**Rejected**: rewriting the query. Every index of these tables starts with the version, so with old statistics the planner cannot tell a good index
from a bad one, whatever the form of the query.

Constitution: no new domain concept, source, privilege or cost; storage and rollback stay as in 027.
