# Replay Event History fixtures

Committed Temporal Event Histories for `RunTaskWorkflow` / `CommitTaskWorkflow`
replay gating (FR-ORCH-036).

## Rules

- Histories come from real executions via:
  - `scripts/generate-replay-fixtures.cjs` (TA005 cancellation stubs)
  - `scripts/generate-ta011-replay-fixture.cjs` (TA011 full pipeline with fake Activities)
  - `scripts/generate-ta012-replay-fixture.cjs` (TA012 CommitTaskWorkflow with fake commit Activity)
  - `scripts/generate-ta016-replay-fixture.cjs` (TA016 ReadyForExplicitCommit; do not overwrite for TA017)
  - `scripts/generate-ta017-replay-fixture.cjs` (TA017 two-task Continue-As-New: source + continuation)
  - `scripts/generate-ta018-replay-fixture.cjs` (TA018 RemotePublicationWorkflow with fake publish Activity)
- `test:replay` **loads** fixtures only; it never regenerates or overwrites them.
- Regeneration is an explicit developer operation (requires host `temporal` CLI):

  ```bash
  npm --prefix agent-orchestration run replay:fixtures:generate -- --force
  npm --prefix agent-orchestration run replay:fixtures:generate:ta011 -- --force
  npm --prefix agent-orchestration run replay:fixtures:generate:ta012 -- --force
  npm --prefix agent-orchestration run replay:fixtures:generate:ta016 -- --force
  npm --prefix agent-orchestration run replay:fixtures:generate:ta017 -- --force
  npm --prefix agent-orchestration run replay:fixtures:generate:ta018 -- --force
  ```

- Fixtures must not contain secrets, credentials, Task Tokens, prompts, raw
  artifact bytes, or machine-specific absolute paths (FR-ORCH-019 / FR-ORCH-035).
  Safety validation is shared between generation (before write) and `test:replay`:
  it inspects raw history text and every Temporal Payload after **strict**
  canonical Base64 decode. Payload `metadata.encoding` must be present, valid,
  and an explicitly supported inspectable encoding (TA005 fixtures use
  `json/plain`). Missing, malformed, or unsupported/non-inspectable encodings
  fail closed — the gate does not claim safety for opaque payload bytes.

## Fail-closed discovery invariant

`test:replay` enumerates `test/fixtures/replay/*.history.json` from the
filesystem (sorted), requires at least the TA005+TA011+TA012+TA016+TA017 minimum
population below, and replays **every** discovered file with
`Worker.runReplayHistory` using namespace `lewo-agent-dev` (same as fixture
generation / `TEST_NAMESPACE`) so `workflowInfo().namespace`-derived
`ExecutionScopeKey` checks match recorded child results.

Workflow IDs are taken from each history’s `WorkflowExecutionStarted` attributes.
There is no hard-coded allowlist that can omit a committed `*.history.json`
while keeping `test:replay` green: an additional committed history is discovered
and must replay successfully.

## Current fixtures (minimum population)

| File | Scenario | Policies | Scope notes |
|------|----------|----------|-------------|
| `run-task-cancel-scope-a.history.json` | TA004/TA005 cancel lifecycle | Agent `1.0.0`, Orchestration `1.0.0` | `replay-repo-a` / correlation A |
| `run-task-cancel-scope-b.history.json` | TA004/TA005 cancel lifecycle | Agent `1.0.0`, Orchestration `1.0.0` | `replay-repo-b` / correlation B |
| `run-task-ta011-happy.history.json` | TA011 full pipeline → ReadyForCommit | Agent `1.0.0`, Orchestration `1.0.0` | patch `ta011-full-pipeline-v1` |
| `commit-task-ta012-happy.history.json` | TA012 CommitTaskWorkflow → committed | n/a (commit Workflow) | fake `commitAcceptedRevision` on `agent-commit` |
| `development-run-ta016-ready.history.json` | TA016 ReadyForExplicitCommit (no TA017 patch) | Agent `1.0.0`, Orchestration `1.0.0` | must not start CommitTask |
| `development-run-ta017-can-source.history.json` | TA017 first Run: Ready→Commit→TrustedTaskCompletion→Continue-As-New | Agent `1.0.0`, Orchestration `1.0.0` | patch `ta017-autonomous-loop-v1`; compact checkpoint CAN payload |
| `development-run-ta017-can-continuation.history.json` | TA017 continued Run: checkpoint→second task→campaign completed | Agent `1.0.0`, Orchestration `1.0.0` | same execution chain; no further CAN |
| `remote-publication-ta018-happy.history.json` | TA018 RemotePublicationWorkflow → published | n/a (publication Workflow) | fake `publishRemoteRevision` on `agent-publisher` |

Policy versions are asserted in `test:replay` by decoding the
`WorkflowExecutionStarted` input payload (not README metadata alone).
Pre-TA011 cancellation histories replay via the Workflow patch compatibility branch.
