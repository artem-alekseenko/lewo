# Current specification

This directory describes the product rules that are valid now, one file per module. It was written by feature
[031](../../specs/031-current-state-baseline/spec.md).

## Authority

This directory and the accepted ADRs in [`docs/adr/`](../adr/README.md) are the product authority. A rule here states what is valid;
an ADR records why it was decided. The constitution in `.specify/memory/constitution.md` stays above both. Until the owner accepts the
coverage table of 031 (FR-003, FR-004) the old specifications under `specs/` also stay valid, and a difference between an old text and
the code stays open in [`differences.md`](../../specs/031-current-state-baseline/coverage/differences.md) until the owner answers it. A
new feature changes a rule here, or adds one, in the same change that builds it.

## Modules

| Module | Prefix | File |
|---|---|---|
| Identity and access | `IDA` | [`identity-and-access.md`](identity-and-access.md) |
| Account policy | `POL` | [`account-policy.md`](account-policy.md) |
| Language profile | `LPR` | [`language-profile.md`](language-profile.md) |
| Onboarding | `ONB` | [`onboarding.md`](onboarding.md) |
| Knowledge | `KNO` | [`knowledge.md`](knowledge.md) |
| Learning | `LRN` | [`learning.md`](learning.md) |
| Web client | `WEB` | [`web-client.md`](web-client.md) |
| Delivery and operation | `OPS` | [`delivery-and-operation.md`](delivery-and-operation.md) |
| Development process | `DEV` | `development-process.md`, written after the orchestrator is reduced (see [orchestrator.md](../../specs/031-current-state-baseline/orchestrator.md)); until then `AGENTS.md` and `.agent/` |

## Identifiers

A requirement has the identifier `<prefix>-<number>`, states one checkable rule and carries no task number. Each rule has one identifier
in one module; another module refers to it by that identifier and does not repeat it. A removed identifier is not reused. Behaviour that
is not built is listed only under "Not built" in this file.

## Not built

This list joins the gaps of [`docs/product-gap-analysis.md`](../product-gap-analysis.md) of 2026-12-19 that are still open, checked
against the code on 2026-12-26, with the gaps found while the modules were written. The words, meanings, translations, saved words and
the shared knowledge base that the analysis listed as absent are built now (KNO, LRN).

### Product

- Native clients: no Android or iOS client exists; `android` and `ios` are only values of the contract platform field (WEB-001).
- AI for users: the product path calls no AI model (OPS-021), so no AI capability, its privacy text or its retention rules exist.
- Groups and shared learning: no table, route or page lets a user share a vocabulary or progress with another user or group, and no
  role inside the product exists. No teacher, parent or child access exists (OPS-015).
- Payments: no payment or billing data or provider exists (OPS-015); access after the open beta comes only from an entitlement granted by
  the administration command (POL-010, POL-023).

### Account policy

- Published legal documents: no approved Terms of Service or Privacy Notice is in the production registry and no command publishes one
  (POL-001), so nobody passes the account gate on lewo.app.
- Agreed retention periods for learning content: the open question of the analysis (logs 60 days against six months, deletion of
  inactive accounts) has no decision; only the periods of OPS-020 and the settings of OPS-014 exist.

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

- Other knowledge sources: the only source is the local Wiktextract dictionary (KNO-006); no translator, AI or other external source
  exists, and the configuration refuses a `machine_learned` source (KNO-007).
- Canonical knowledge: no validation step promotes a record to `canonical` (KNO-005). A sense is stored as `candidate` and becomes
  `withdrawn` only when its source no longer confirms it (KNO-020, KNO-021).
- Usage examples: no table or field holds an example sentence of a sense.
- Cleaning the quota ledger: no code deletes or aggregates the rows of earlier periods of `knowledge.source_quota_ledger` (D-010). The only
  source declares no quota, so the ledger stays empty.

### Learning

- Reviews, review schedules, probes and skill states: no table, type, route, worker or page exists for them, so a saved word is never
  reviewed or scheduled and no skill state is kept.
- Own meanings and translations: a learner cannot enter a meaning or a translation; a save selects only senses that knowledge supplies
  (LRN-006).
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
