# Current specification

This directory describes the product rules that are valid now, one file per module. It is being written by feature
[031](../../specs/031-current-state-baseline/spec.md); until the owner accepts its coverage table the old specifications under
`specs/` stay the authority.

## Modules

| Module | Prefix | File |
|---|---|---|
| Identity and access | `IDA` | `identity-and-access.md` |
| Account policy | `POL` | `account-policy.md` |
| Language profile | `LPR` | `language-profile.md` |
| Onboarding | `ONB` | `onboarding.md` |
| Knowledge | `KNO` | `knowledge.md` |
| Learning | `LRN` | `learning.md` |
| Web client | `WEB` | `web-client.md` |
| Delivery and operation | `OPS` | `delivery-and-operation.md` |
| Development process | `DEV` | `development-process.md` |

## Identifiers

A requirement has the identifier `<prefix>-<number>`, states one checkable rule and carries no task number. Behaviour that is not
built is listed only under "Not built" in this file.

## Not built

### Onboarding

- Starting the layout experiment: no route or command moves `language-profile-onboarding-layout` from `draft` to `active`, and the
  activation conditions (passing contract, security, accessibility, localization and instrumentation tests, approved decisions, reliable
  adult eligibility) are not checked by any code.
- Recording a confirmed privacy, consent, security, child-safety, payment or accessibility regression: no route or command does it. The
  analysis counts a protection regression only for an experiment row already stopped with `protection_regression`.
- Reading the stored analysis snapshots: no route or command returns them.
- A/A fixtures that compare instrumentation between the variants and between the online and offline timing paths.
- An approved product configuration that selects a variant other than guided after the experiment has stopped, and the move to `ended`.

### Knowledge

- Cleaning the quota ledger: no code deletes or aggregates the rows of earlier periods of `knowledge.source_quota_ledger` (D-010). The only
  source declares no quota, so the ledger stays empty.

### Learning

- Reviews, review schedules, probes and skill states: no table, type, route, worker or page exists for them, so a saved word is never
  reviewed or scheduled and no skill state is kept.
- Owner export and deletion of learning data: the export and deletion contributions of `learning` (LRN-020) are called by no route, command
  or worker.
- Purging the vocabulary queue on sign-out or account switch: the queue of an account stays in IndexedDB, and the purge of the save
  service is called by no client code (D-013).

### Web client

- Refusing an expired screen document: neither the client nor the server stops a profile mutation from a document after its expiry or
  cache limit; only the seven-day operation expiry (LPR-018) is enforced.
- Starting from the stored document: the document kept in IndexedDB is not rendered after a reload, and the service worker does not cache
  the HTML page, so onboarding cannot start without a connection.
- Queueing a failed exposure: the client sends the exposure once when the gated screen is rendered and drops it when the send fails. No
  client code puts it into the IndexedDB queue, so the ten-attempt and seven-day retry and the late association of a delayed exposure
  never run in the composed client.
- Sending the mutation while an exposure request is outstanding: reconnection waits until a queued exposure request settles, and the
  request has no timeout.
- A Content Security Policy header: no response sets one.
- Browser acceptance: the recorded Chrome, Edge and Firefox runs of the release candidate pass the guided flow and fail the compact and
  safe fallback flows, and no Safari.app run exists.
- Screen-reader runs on Windows and macOS: none is recorded; the onboarding screens are checked only by axe-core.

### Delivery and operation

- Owner export and deletion: the contributions of `identity_access`, `language_profile` and `onboarding` (OPS-013, OPS-014) are called by no
  route, command or worker, so no owner can obtain an export or a deletion, and the deadlines of 30 days for the active store and 90 days
  for backups are not enforced.
- Alert delivery: alerts exist only as log records and counted outcomes (OPS-019); the repository sends no alert to a person, and its
  collector configuration exports traces and metrics only to the debug output.
- Measuring the infrastructure cost of the running service: only the projected worksheet of OPS-022 exists.
- Requiring the candidate status: no ruleset or branch protection makes `production-candidate/readiness` (OPS-051) a required check before
  a merge. The status is compared by hand, as the release runbook says, and CI on `main` verifies the candidate again (OPS-053).
- Separate review of automation trust rules: no ruleset, branch protection or CODEOWNERS file requires a separate review of a change to
  the workflows or the release policy (OPS-049) before it reaches `main`.

## Coverage

The coverage of each old specification is in
[`specs/031-current-state-baseline/coverage/`](../../specs/031-current-state-baseline/coverage/), checked by
`backend/crates/lewo_tests/tests/specification_coverage.rs`.
