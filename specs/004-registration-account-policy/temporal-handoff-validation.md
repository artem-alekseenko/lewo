# Temporal handoff prerequisite validation — 2026-10-08

Scope: feature-scoped completion projection and Temporal-first repository guidance.
This is not account_policy product validation or production release approval.
The user explicitly authorized the control-plane prerequisite on 2026-10-08.

## Change and authority

- `AGENTS.md`: coordinators propose Temporal before implementing feature task
  lists; frozen-task executors/reviewers do not recursively launch campaigns.
- Prepare/measure inputs carry the existing Git-bound task authority; their
  canonical cache identities include it. Old absent-field bytes stay unchanged.
- Workflow patch `feature-scoped-completion-tracking-v1` preserves historical
  activity input shapes during replay. No old histories are regenerated.
- New single-file features project only their own tasks/baseline, prove frozen
  definitions and reject symlink paths. Legacy 001 remains an exact-source path.
- Tests that assumed 001 always had a next task now test the completed terminal
  state. Preflight command coverage uses an isolated Git fixture instead of
  manufacturing unfinished work in the real 001 baseline.

## Checks

All orchestration checks use Node 26.5.0 as required by that package. Web checks
are not part of this prerequisite; feature tasks must use Node 24.18.0 for web.

- `npm --prefix agent-orchestration run typecheck`: passed.
- `npm --prefix agent-orchestration run typecheck:types`: passed.
- `npm --prefix agent-orchestration run verify:sdk-pins`: passed (1.21.1).
- `npm --prefix agent-orchestration run test:replay`: 9 passed, no failures;
  every committed history was discovered and replayed.
- `npm --prefix agent-orchestration run test:integration`: 160 passed, no failures.
- Feature regression coverage: overlapping 004/001 task IDs, idempotent retry,
  interrupted two-file projection, proof/identity/definition mismatches,
  baseline disagreement, symlink redirection, cache identity, and real isolated
  WorkspaceService prepare/cached-retry/measure execution.
- Final complete serial unit run from `agent-orchestration/`:
  `node --test --test-concurrency=1 --test-reporter=spec dist-test/test/*.test.js`:
  1556 passed, no failures or skipped tests (127.8 seconds).
- `git diff --check`: passed before committing the prerequisite.

## Failed attempts retained

The first sandboxed targeted run could not execute successfully. Outside the
sandbox, one new decoder test failed because its synthetic execution scope used
the wrong wire grammar; the fixture was corrected to canonical Base32.

The first full unit run: 1552/1555 passed, with three obsolete product-frontier
assumptions failing because 001 is complete. Those tests were corrected without
altering 001. Their focused rerun passed.

The second full unit run: 1555/1556 passed, with one maintenance-lock concurrency
test failing. The same test passed when run in isolation; its production code
and assertions were not modified. This intermittent result is not hidden.

Two direct diagnostic runs were mistakenly launched from the repository root,
not the orchestration package directory, causing missing-fixture/path failures.
They are invalid gate evidence. The subsequent complete serial run uses the
package directory and retains all tests.

## Admission and operational boundaries

The local Temporal server was started without workers first. Listing Running
workflows in namespace `lewo-agent-dev` returned an empty list. Existing Temporal
persistence was preserved. No old campaign was resumed or cancelled.

The intended campaign uses repository key `lewo`, explicit target ref
`refs/heads/004-registration-account-policy`, this feature's exact committed
`tasks.md`, native fresh-plan `development:start` and a six-phase execution window.
Its sibling empty baseline is for completion projection, not legacy adoption. Publisher
is not enabled. No deploy, remote push, production administration or change to
config-cherryserver is authorized by this handoff. All production gates remain
closed. Local test infrastructure is not production deployment evidence.

The first operator preflight attempt rejected the empty baseline with
`completedSourceTaskIds must be non-empty`: that CLI is adoption-only. No workflow
was created. The fresh-plan start path is used instead; it proves live runtime
freshness and binds the committed plan without claiming prior accepted tasks.
