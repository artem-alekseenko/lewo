# SC-002 load test

- Task: LEWO-018-T065
- Status: **NOT MEASURED** (2026-12-21). SC-002 has no result yet; see the blocked run below.
- Scenario: `deploy/k6/vocabulary_capacity.js`

## Result

| Gate | Required | Measured | Verdict |
| --- | --- | --- | --- |
| Lookup latency p95 | < 500 ms | not measured | open |
| Save latency p95 | < 500 ms | not measured | open |
| Errors, lookups and saves together | < 0.5% | not measured | open |
| Lookups that repeat a stored word | 50% | not measured | open |

A local isolated run was attempted on 2026-12-21 (Compose project `lewo-018-load`,
`fixture-v1` imported and activated, 25 Firebase test users). It stopped before the
vocabulary scenario: the k6 identity fixture marks users as consented only in
`identity_access`, and the account policy (feature 004) recomputes the state on every sync
and answers `403 consent_required`. The existing onboarding k6 run fails the same way, so
the gap predates 018. Fixing the fixture and measuring SC-002 is a follow-up
(`followups/018-vocabulary-core.md`). SC-002 stays open until then.

## Owner decision: SC-002 pace

SC-002 originally asked for one save every 5 seconds, 12 a minute, above the CL-002 limit
of 10 mutations a minute, so the run would fail on `429` alone (about 0.83% of saves, by
calculation). On 2026-12-21 the owner changed SC-002 to one save every 6 seconds, 10 a
minute. `ITERATION_SECONDS` is 6. The summary field `rateLimited` still separates `429`
from other errors.

## How to run

1. Start a separate non-production stack from `deploy/compose.yaml`. Import and activate
   the `fixture-v1` snapshot and set the vocabulary variables as in
   `deploy/ansible/knowledge-import-runbook.md`. A fresh database also needs approved
   `terms` and `privacy` rows in `account_policy.documents`.
2. Create 25 users with `deploy/k6-fixture/README.md`. Run `deploy/scripts/run-k6.sh` once
   to onboard them. This gives each user the set en, ar, he.
3. Run the scenario:

   ```bash
   export LEWO_VOCABULARY_ENABLED=true
   export LEWO_K6_SUMMARY_DIR="$PWD/deploy/k6/outgoing"
   deploy/scripts/run-k6.sh --vocabulary
   ```

4. Copy the numbers from `vocabulary-summary.json` into the table above, with the date, the
   image digest and the host. The command exits with an error when a gate is missed.

The run applies `deploy/k6/vocabulary.compose.yaml`, which makes k6 the trusted proxy peer.
Without it, all 25 users share one address and its limit of 120 requests a minute.

## What the scenario does not cover

- With the set en, ar, he, only `dog` in `fixture-v1` can be saved. The first save of a user
  creates the entry; later saves return the existing one.
- New words are random forms that the snapshot does not contain. They read the storage and
  the snapshot and write a lookup record, but they do not combine or store new meanings.
