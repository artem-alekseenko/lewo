# Reduction of the development orchestrator

Direct work after the product campaign (FR-014). Each step is one or more small commits with `ao-check` passing. No step starts while a
campaign is running or paused.

| Step | Change | Done when |
|---|---|---|
| O1 | Confirm that no campaign is open. Save unaccepted work in `wip/` branches | The list of campaigns is recorded |
| O2 | Remove the task format of 001 from `completion-tracking.ts` and the named checks; delete `scripts/tasks/` and its tests | No source file names 001 |
| O3 | Keep only the present branch of all 14 `patched` names; delete replay fixtures and generators of old versions | No `patched(` in the source |
| O4 | Remove decoders and types of versions that no present producer writes | Each removed version is shown to have no producer |
| O5 | Delete `deploy/production`, the Ansible role and the lifecycle code that only they use | The import graph from the present commands has no missing file |
| O6 | Point `.agent/policy-set.json`, its verifier tests, `AGENTS.md` and Spec Kit guidance to `docs/specification/` and `contracts/`; add the rule of FR-015 | Policy checks pass |
| O7 | Write `docs/specification/development-process.md` and the coverage of 002, 003 and 007 | `specification_coverage` passes for them |
| O8 | Add the reset command of FR-012 with its tests | It refuses open campaigns and prints both lists |
| O9 | **Owner approval of the printed list.** Reset the local data | Incidents, follow-ups and profile are byte-identical |
| O10 | Run a campaign of two small tasks, with one pause and resume | Both commits are accepted |

If a removal turns out to need a redesign, it is left in place and reported (L1).

## Results

O1 to O8 and O10 are done (O10 with feature 032); O9 is open. One version remains of every campaign format: the checkpoint, the orchestration policy, the review authorization, the
cleanup record, the executor draft, the agent outcome and the model invocation record.

`development:reset` prints and deletes the local campaign data (O8). `docs/specification/development-process.md` holds the present rules, and
002, 003 and 007 have coverage tables (O7). While they were written, three old rules turned out never to have been built or to have been
dropped earlier: Search Attributes (FR-ORCH-037), a separate count of selected tests and a pause for a missing check (007).

Unaccepted work of three old campaign worktrees is saved in the local branches `wip/006-isolated-test-stand/after-t021`,
`wip/001-language-profile-onboarding/after-t331` and `wip/001-language-profile-onboarding/after-t331-retry`.

To delete together with the old specifications: `agent-orchestration/test/TA0*-coverage.md` and
`docs/temporal-development-architecture.md`, a proposal of 2026-12-18 about the orchestrator before the reduction.

Left in place under L1, because their removal needs a change of many fixtures or of behaviour and they add no version branch to a Workflow:

- a plan without phases or without the ordinary-checks authority is still accepted by the decoders; the present commands always write both;
- `CommittedResult.checkoutSynchronization` may be absent, and then the campaign pauses as not proven;
- `CommitAcceptedRevisionInput.commitMessageFormat` is optional; the CommitTask Workflow always sets it;
- `LEWO_RUNTIME_MODE=production` and its configuration checks remain in the Workers, although no production deployment exists.
