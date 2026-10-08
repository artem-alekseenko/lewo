# Feature 004 execution handoff

## Scope and authority

Only `004-registration-account-policy` is active. Read this feature's spec, plan,
research, data model, ADR, contracts and assigned task before implementation.
Read `artifacts/rollout/policy-principal-producer-handoff.md` completely and retain
its fail-closed boundaries. Feature 001 T001–T332 and historical execution records
are completed context, not an execution queue. Never modify their status records.

This checkpoint contains unfinished implementation, NOT accepted task completions.
All 25 tasks require their own verification/review; the adoption baseline is empty.
Inspect and finish existing code rather than replace it or infer completion from
its presence. Limit each execution to the assigned task, including its tests.

## Existing scaffold requiring review

- account_policy domain/application/repository/digest/admin/rights/runtime and SQL
  migration; API composition, fourth DB pool, verified email, policy routes/gate.
- Memory-only Firebase auth session, registration/linking UI and policy client.
- Domain boundary/parser/digest tests and a few existing fixture adjustments.

Most planned integration, security, recovery, accessibility and browser tests have
not been implemented. Packaging, CI, telemetry and retention remain incomplete.
Review exact retry after document changes; expired revision recovery; concurrent
sync and administration; role ownership and migration replay; error contracts;
rate-limit ordering; bounded evidence/response sizes; deletion/audit behavior;
provider collision ownership; stale async/auth races; stable client retry IDs;
locale/focus behavior and contract fixtures. These are review targets, not proven
defects or an exhaustive list. Do not weaken tests to accept this scaffold.

## Verification known before handoff

Earlier local checks passed contract generation (Node 24.18.0), account_policy
and api_runtime cargo check, and web typecheck. These are not final validation.
Workspace test compilation failed on an old three-schema fixture; a four-schema
adjustment exists but the full rerun has not been verified. A web run had 628
passes and 5 failures (Firebase initialization/test assumptions plus a renderer
timeout); subsequent fixes are not a verified green rerun. TypeSpec npm audit
reported four high tooling findings; their impact remains to be assessed.
Database, crash/concurrency, role, browser and capacity checks are not passed.
Record fresh commands and results for each assigned task.

Use root rust-toolchain.toml and Node 24.18.0 for web/contracts. The separate
agent-orchestration package requires its own Node 26.5.0; this does not authorize
using Node 26 for web. Before frontend work use modern-web-guidance.

## Operational restrictions

No deployment, VPS, DNS/TLS, Vault, Ansible, remote push, OAuth publication,
Firebase Console mutations or changes to config-cherryserver. No Email Link,
Analytics, new providers, billing, A/B activation or invented legal approvals.
No real API keys, credentials, raw identity or consent evidence in artifacts.
Only local test fixtures may supply legal documents. Production gates stay closed.
Feature completion requires speckit-converge and all applicable final checks;
a later release needs a new immutable RC, not the old T297 image.

## Temporal admission prerequisite discovered on 2026-10-08

Do not start the campaign until completion projection is feature-safe and tested.
`agent-orchestration/src/workspace/completion-tracking.ts` hardcodes feature 001,
and its prepare/measure calls carry repository/task keys but no source-plan
authority. A new task with the same T-number can be mistaken for an old marker.
Changing only the source-plan locator or target branch does not fix this.
Do not change repositoryKey to bypass it: that also bypasses LEWO-specific
validation command derivation and backend family gate selection.

The owner authorized the separate prerequisite: bind projection to trusted plan authority, retain
legacy compatibility, test that 004 cannot mutate 001, and verify control-plane
unit/integration/replay behavior before freezing a new runtime identity.

The correction carries frozen task authority through prepare/measure activity
inputs (with replay-compatible patching and cache digest binding), proves the
Git definition and projects only the selected feature's single task file and
baseline. Legacy projection remains for its exact legacy source. Regression
tests include feature 004/001 ID overlap, partial-write retry, proof/definition
mismatches, symlink rejection and real WorkspaceService prepare/measure paths.
Test evidence is recorded separately in temporal-handoff-validation.md.

After that prerequisite, use repositoryKey `lewo`, explicit target
`refs/heads/004-registration-account-policy`, source `specs/004-registration-account-policy/tasks.md`
at its full committed SHA via `development:start` (fresh plan). The empty baseline
in this directory is the feature-local completion projection, not an adoption
claim: `development:preflight`/`development:adopt` require a nonempty legacy baseline.
Never use
the defaults pointing at main/001, and never enable the publisher worker.
At this document's checkpoint no campaign had been started; live campaign status
must be queried from Temporal, not inferred from this static document.
