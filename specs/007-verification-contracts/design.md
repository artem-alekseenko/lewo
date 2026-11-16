# Verification contracts

**Scope update 2026-11-16:** `simplification.md` supersedes conflicting requirements
below for unaccepted tasks. This accepted original design is retained as history;
its adversarial runner analysis and authenticated discovery protocol are deferred.

Status: T001 design. This document is the implementation contract for versioned
task verification, trusted catalog authority, all-task admission preflight,
safe amendments, and unchanged-review loop detection. T002 implements contract
and catalog decoding. T003 implements all-task preflight. T004 implements
snapshot-bound evidence and nonzero discovery proof. T005 implements typed
missing-check requests and the amendment-or-pause path. T006 implements loop
detection. T007 records the end-to-end run. T008 documents operator migration
off the paused feature 006 campaign. This design does not implement those
tasks, does not resume or edit that campaign, and does not deploy, push, or
change production, VPS, Firebase, or infra gates.

Normative product intent is `specs/007-verification-contracts/spec.md`.
Constitution VII (model output is untrusted and is not acceptance) and
constitution XI (tests are part of the feature) stay in force. Existing
orchestrator authority stays in force until a later task lands the behavior
below behind the Temporal patch named here. `.agent/` policies remain process
rules; they do not become the catalog.

## Feature 006 T003 failure

Feature 006 T003 is paused with an unaccepted continuation snapshot. Its frozen
instruction is:

```text
Implement accessible clearly marked test-only draft document delivery and safe
frontend links tied to the explicit test context, retaining the production
origin allowlist and exact version acceptance. Run modern-web-guidance first
and add focused tests.
```

The task has no `(validation: ...)` declaration. It depends on T002, which does
declare closed Cargo identities. The campaign can therefore admit T002, commit
it, and only then select T003.

`deriveTrustedTaskNamedCommands`
(`agent-orchestration/src/workspace/task-named-commands-authority.ts`, schema
`task-named-commands/lewo-declarative-test-v4`) returns an empty command list
for that instruction:

- the `lewo_tests` integration-file pattern does not match;
- there is not exactly one `(validation: ...)` group;
- the only closed legacy profile is `non-root-container-smoke`, which does not
  match a frontend task.

`selectRequiredGates` (`agent-orchestration/src/validation/gates.ts`) then
selects family gates from the live diff. A T003 diff under `web/` matches none
of the families that exist today (`.agent/`, `agent-orchestration/`,
`contracts/`, and the LEWO `backend/` Rust family when `repositoryKey` is
`lewo`). The only selected gate is `git diff --check`. `web/package.json`
already defines the checks the task needs (`typecheck`, `test` / `test:unit`,
`test:a11y`, `test:contract`, Playwright suites) and pins Node `24.18.0`. None
of those identities are derived, and `web/` is not a path family.

`development:preflight` does not walk the plan. It resolves only the next
eligible task and calls `assertTrustedValidationCommandAuthority`, which fails
only when an already derived command string is outside the resolver grammar.
An empty list passes. The executor starts.

Trusted validation can then classify the task as passed on `git diff --check`
alone. Exit status 0 is success (`agent-orchestration/src/validation/classify.ts`).
A Cargo or Vitest invocation that selects zero tests would also be success,
because nothing reads a discovery count. The executor's own command history is
copied into the implementation report as descriptive text
(`assemble-report.ts`) and is not gate authority.

The reviewer, applying constitution XI, the task sentence "add focused tests",
and the accessibility requirement, returns `changes_required`. `RunTaskWorkflow`
treats every such verdict as a correction trigger. `admitCorrection` increments
`correctionAttempts` until `maxCorrectionAttempts` on the frozen orchestration
policy (9 on `1.4.0`, so ten complete passes). Nothing compares the blocking
findings with the reviewed tree revision and the trusted validation digest.
The same finding against the same snapshot starts another model call. When the
numeric cap is hit, the terminal result is `blocked` / `correction_limit` /
`correction_limit_exceeded`. That code does not say the required check was
absent from trusted authority. The continuation snapshot is kept, but the
operator diagnosis is the wrong one.

A correction cannot repair the gap inside the running campaign:

- the task definition digest is frozen, so the model cannot add a
  `(validation: ...)` clause that becomes authority;
- the declarative vocabulary has no web, browser, contract-suite, or Node
  `24.18.0` identity;
- `SAFE_NPM_PREFIX_RUN` would accept `npm --prefix web run <script>` if that
  string were somehow supplied, and npm would then execute `scripts.<script>`
  from the worktree `package.json`. The executor can edit that file. The spec
  forbids untrusted npm scripts and unreviewed runners becoming authority;
- `modern-web-guidance` is an editor skill, not a deterministic gate. Putting
  it in a command string would ask the validator to run an untrusted
  instruction.

The repeated loop is that structural gap, not a flaky test.

The same hole survives a schema-valid contract when that contract's own
`requiredChecks` is treated as the only list of what the task must contain.
A frontend task whose contract lists only `git.diff-check` then has a
non-empty, catalog-resolvable check list. Nothing in that list tells
admission that a web test was mandatory, and diff-selected families run only
after a candidate tree exists, so they cannot refuse the start. The missing
piece is a frozen source, outside the contract's check list and outside the
candidate diff, of the checks the task is required to list, plus a preflight
comparison that fails when the contract omits one.

Naming `web.vitest` or `web.playwright` in that contract does not by itself
make the run trusted. Vitest loads `web/vite.config.ts`, and the repository
modules that file imports execute as configuration. The indexed
`web/playwright.config.ts` sets `webServer.command` to `npm run dev`, which
is a script lookup in the candidate `web/package.json`. The orchestrator
family gates in `gates.ts` are the npm strings
`npm --prefix agent-orchestration run typecheck` and
`npm --prefix agent-orchestration run test:unit`, so a catalog that both
keeps those argv and rejects every npm argv cannot represent them. Candidate
tests and build programs are untrusted code. An immutable snapshot and the
current validation child environment allowlist do not confine them or hide
worker secrets. The runner-authority, family-identity, and sandbox sections
below are the new-authority rules for those holes. Two further holes remain
if those rules stop at a read-only mount and a stdout parser. Candidate tests
share the gate's stdout with the runner, so a printed Cargo, Vitest, or
Playwright summary can make a zero-test run look selected. The evidence
section therefore accepts `selectedCaseCount` only from an authenticated
runner-parent record written by the sandbox entry pid, never from that
stream, and never from a descriptor or integer a Cargo descendant can
write. Separately, the pinned
`scripts/contracts/verify-generated.sh` installs from the npm registry,
deletes and regenerates `generated/`, and runs Git comparisons against HEAD.
A read-only snapshot, an empty `HOME`, no Git directory, and `--unshare-net`
stop that script before those checks. The sandbox section gives this one
gate a private writable workspace, a stripped read-only baseline, and a
pinned offline package cache, and it still does not mount host network or
host state. Histories without patch `verification-contracts-v1` do not gain
any of these rules on replay.

## Authority split

Three authorities stay distinct. None of them is the executor worktree.

Trusted runner authority is the campaign-frozen catalog: check identity,
parameter schema, toolchain id, argv template, runner pins, whether
discovery proof is required, and the closed admission profiles below. It is
loaded from the Git revision the campaign bound (`planSourceRevision` or the
same trusted revision the catalog locator names). It is not read from the
executor worktree.

Trusted admission authority is the campaign-frozen obligation assignment:
which profile applies to each plan task, and any task-specific parameter
bindings that profile leaves open. It names the checks the contract is
required to list. It is not derived from `requiredChecks`, from instruction
prose, or from a later diff. The contract is the plan's selected check list
and is compared with this authority. A contract cannot choose, shrink, or
replace its profile.

Snapshot content is the candidate tree: product code, tests, and any edited
scripts that are the subject of a check. Tests are not the runner. Executable
configuration, repository modules that run while that configuration loads,
lockfile entries for runner packages, and commands those files spawn are
runner authority. A candidate diff that changes any path in that closed set,
or that adds a config file the set requires to stay absent, fails the check
with `runner_authority_mutated` and does not spawn. The bytes that execute
are the trusted-revision bytes, or a catalog overlay defined below, never
the candidate's copy.

Executor `commandsAttempted` remains a hint. It cannot add a gate, satisfy a
gate, or prove discovery.

Checkbox state and `development-baseline.json` remain non-authority for
completion, as they are today.

## Versioned task verification contract

Schema `task-verification-contract/1`. One contract per task key, stored in a
plan-level document at a repository-relative locator frozen with the campaign.
The locator is campaign input, not a path invented at validation time. The
contract is not prose in the task instruction and is not a shell command.

Canonical shape. The example is a contract that covers profile
`web-frontend`. Shape validity does not imply coverage: the same schema with
only `git.diff-check` is still a legal document and still fails preflight
when that profile is assigned.

```json
{
  "schemaVersion": "task-verification-contract/1",
  "taskKey": "t003",
  "requiredChecks": [
    {
      "checkId": "git.diff-check",
      "parameters": {}
    },
    {
      "checkId": "web.typecheck",
      "parameters": { "project": "web" }
    },
    {
      "checkId": "web.vitest",
      "parameters": { "project": "web", "suite": "unit" }
    }
  ]
}
```

Rules:

- `requiredChecks` is a non-empty array for a task that runs under
  verification-contract authority. Order is source order. Duplicate
  `(checkId, canonical parameters)` pairs are rejected. A non-empty
  resolvable list is necessary and is not sufficient: coverage of the frozen
  obligation assignment is a separate preflight check.
- The contract document has only `schemaVersion`, `taskKey`, and
  `requiredChecks`. It has no `obligationProfileId`, `profileIds`,
  `mandatoryChecks`, catalog digest, or assignment digest. A contract that
  tries to name its own profile is rejected as an extra key. The profile
  comes only from the obligation assignment.
- A check object has only `checkId` and `parameters`. No `argv`, no shell
  string, no script name, no environment map, no working-directory override.
  `parameters` is always a JSON object. A check with no parameters uses `{}`.
- Parameters are a JSON object whose keys and value types are exactly the
  catalog entry's parameter schema. Unknown keys fail closed. Strings that
  contain shell metacharacters, newlines, NUL, absolute paths, or `..` fail
  closed even if the schema is otherwise a string.
- The contract does not name a catalog digest. Catalog identity is the
  campaign binding below, so a task cannot point at a different catalog.
- Digest of the canonical UTF-8 contract is `contractDigest`. It is part of
  validation evidence and of any later amendment chain. It is not a substitute
  for the existing Speckit `definitionDigest`. Existing task definition
  digests stay on `task-definition/speckit-v1` and do not change merely
  because a contract document exists beside them.
- Absence of a contract is legal only for campaigns that did not bind
  verification-contract authority. A campaign that binds the new authority
  rejects every plan task that lacks a contract.

Legacy `(validation: ...)` declarations and `TASK_VALIDATION_PROFILES` remain
the decoder for campaigns that did not take the new patch. New-authority
campaigns do not parse shell out of instruction text and do not accept a
raw command string as a check.

## Trusted catalog

Schema `verification-catalog/1`. The catalog is data at a trusted revision,
not a function the executor can edit.

Campaign binding, recorded in workflow input when the patch is on:

```text
catalogAuthority = {
  schemaVersion: "verification-catalog-binding/1",
  sourceRevision,          // full Git commit, same trust class as planSourceRevision
  locator,                 // repo-relative catalog file
  catalogDigest            // sha256 of the exact bytes at that revision
}
```

Resolution reads those bytes from the trusted revision. Bytes in the candidate
worktree are ignored. A digest mismatch with the recorded binding fails closed.
A later commit that edits the catalog does not retarget a campaign that already
recorded `catalogDigest`.

Each catalog entry:

| Field | Meaning |
| --- | --- |
| `checkId` | Stable dotted identifier. Not a command line. |
| `parameterSchema` | Closed keys, enums, and identifier grammars. No free argv. |
| `toolchainId` | `orchestrator-node`, `web-node`, or `rust`. |
| `argvTemplate` | Tokens. Placeholders substitute only schema-validated parameters. The executable is the toolchain binary plus, when the tool is a package bin, the entry recorded in the trusted lockfile. It is never `node_modules/.bin` from the candidate tree and never an `npm` script. |
| `runnerAuthority` | Closed `configPaths`, `configDependencies`, `spawnedCommands`, package-bin identity, and the byte identity of those paths at the trusted revision. Covered by `catalogDigest`. |
| `sandbox` | `required` or `not_applicable`. `git.diff-check` is `not_applicable`. Every other check in this catalog is `required`. |
| `discovery` | `required` or `not_applicable`. |
| `allowedMutationPaths` | Optional exact repo-relative paths a gate may write inside the sandbox-private writable area. Empty means the gate must not mutate the tree. |

Toolchain pins, fixed by this repository and not overridable per task:

| `toolchainId` | Pin | Source |
| --- | --- | --- |
| `orchestrator-node` | Node `26.5.0` (range `>=26.5.0 <27`) | `agent-orchestration/.nvmrc`, `agent-orchestration/package.json` engines |
| `web-node` | Node `24.18.0` exactly | `web/package.json` engines |
| `rust` | `1.97.1` with `rustfmt` and `clippy` | `rust-toolchain.toml` |

If the named toolchain is absent on the validation worker, preflight fails
before any executor starts. The failure names `toolchainId`, the expected pin,
and the task keys whose contracts need it. It is not a review correction.

Initial check identities the catalog must be able to represent, with bounded
parameters and no shell. T002 owns the decoder and the adversarial tests.
The identities below are the closed new-authority set. Each row states the
exact runner argv. Where today's family gate is an npm script string, the
new-authority identity is the direct argv in the migration below, not that
npm string. Histories without the patch keep the historical command identity.
Replay does not rewrite one into the other.

| `checkId` | Parameters | Discovery | Exact runner authority |
| --- | --- | --- | --- |
| `git.diff-check` | empty object | not applicable | Argv `git`, `diff`, `--check`. Sandbox `not_applicable`. The contract records `"parameters": {}`. |
| `cargo.test` | `package` enum `account_policy`, `api_runtime`, `lewo_tests`; optional `target`; optional `filter`; both identifiers use the current safe Cargo grammar | required | Existing `--locked --manifest-path backend/Cargo.toml` form. No extra Cargo flags from the task. New-authority argv also passes the catalog-constant discovery-runner `--config` from the evidence section. Legacy replay does not. Cargo config pins below. |
| `cargo.fmt-check` | none | not applicable | `cargo fmt --manifest-path backend/Cargo.toml --all -- --check`. Selected only when `repositoryKey` is `lewo`. |
| `cargo.check` | none | not applicable | `cargo check --locked --workspace --all-targets --manifest-path backend/Cargo.toml`. This is today's fourth LEWO backend family command. Selected only when `repositoryKey` is `lewo`. |
| `cargo.clippy` | none | not applicable | `cargo clippy --locked --workspace --all-targets --manifest-path backend/Cargo.toml -- -D warnings`. Selected only when `repositoryKey` is `lewo`. |
| `cargo.workspace-test` | none | required | `cargo test --locked --workspace --manifest-path backend/Cargo.toml architecture_ -- --nocapture`, plus the same catalog-constant discovery-runner `--config`. Selected only when `repositoryKey` is `lewo`. Legacy replay keeps today's argv without that `--config`. `--nocapture` is why test stdout cannot be the discovery record. |
| `contracts.verify-generated` | none | not applicable | Argv is exactly `bash`, `scripts/contracts/verify-generated.sh`. The script path is not a parameter. The script is runner authority, as are the package manifests it invokes through npm: `specs/001-language-profile-onboarding/contracts/package.json`, its lockfile, `specs/004-registration-account-policy/contracts/package.json`, and its lockfile. Those `scripts.check` and `scripts.generate` bodies stay `tsp compile` as frozen at the trusted revision. A candidate edit to the script or to those manifests is `runner_authority_mutated` and does not run. The catalog entry itself is not an npm argv and has no script-name parameter. Execution uses the contracts workspace in the sandbox section: private writable copy, read-only stripped Git baseline, and offline npm cache. The script bytes do not change to gain that workspace. |
| `policy.verify` | none | not applicable | Argv `python3`, `scripts/verify-agent-policies.py`. |
| `policy.unittest` | none | not applicable | Argv `python3`, `-m`, `unittest`, `scripts.tests.test_verify_agent_policies`. |
| `orchestrator.typecheck` | none | not applicable | Direct `tsc` sequence below. Not an npm script and not "any npm script". |
| `orchestrator.unit-test` | none | required | Ordered direct sequence below. Not an npm script and not a shell `&&`. |
| `web.typecheck` | `project` enum `web` | not applicable | `node` on the trusted `vue-tsc` bin, arguments `--noEmit`, `-p`, `web/tsconfig.json`, under toolchain `web-node`. |
| `web.vitest` | `project` enum `web`; `suite` enum `unit`, `a11y`, `contract`; optional safe `filter` | required | `node -r` the trusted discovery-seal module, then the trusted `vitest` bin, argument `run`, plus the catalog-constant suite root (`tests/accessibility`, `tests/contract`, or no extra root for `unit`), `--config` pointed at the materialized trusted config. The seal path is not a contract parameter. |
| `web.playwright` | `project` enum `web`; `suite` enum `e2e`, `e2e-onboarding-online`, `offline`, `localization` | required | `node -r` the trusted discovery-seal module, then the trusted Playwright bin, catalog-constant spec path (`tests/e2e`, `tests/e2e/onboarding-online.spec.ts`, `tests/e2e/offline.spec.ts`, or `tests/e2e/localization.spec.ts`), `--config` pointed at the materialized config that has no `webServer`. The dev server is a separate catalog spawn, not `npm run dev`. The seal path is not a contract parameter. |

A parameters cell that is empty, or was previously "none beyond the existing
family shape", is parameter schema `{}`. Profiles and contracts record
`"parameters": {}` for those checks. They do not omit the field.

Forbidden catalog shapes, rejected at catalog decode with
`runner_spawn_untrusted` and never executed:

- any entry whose argv is `npm`, `npm run`, `pnpm`, `yarn`, or `npx`, including the historical strings `npm --prefix agent-orchestration run typecheck` and `npm --prefix agent-orchestration run test:unit`;
- a parameter that is a script name, a shell fragment, or an executable path;
- interpolation that concatenates unquoted task prose into argv;
- a generic "run this package.json script" entry;
- a check that shells out to `modern-web-guidance` or any other skill;
- a `spawnedCommands` entry that is not an exact argv array, or that contains a shell metacharacter.

Those two historical npm strings remain valid inputs of the legacy resolver
in `gates.ts` (`SAFE_NPM_PREFIX_RUN` and `GATE_CATALOG`) for campaigns that
did not take the patch. They are not templates in `verification-catalog/1`.

`modern-web-guidance` stays an executor reading step in task prose. Trusted
evidence that the frontend change is sound is `web.typecheck` plus the Vitest
and Playwright checks the contract lists. Review findings that demand the
skill as if it were a missing trusted command are missing-check requests only
when they name a catalog `checkId`. A demand to execute arbitrary instructions
is an unsafe request and pauses.

Admission profiles are catalog data, covered by `catalogDigest`. They are the
closed meaning of "what a task of this kind must list". They are not selected
by matching instruction prose and not selected by inspecting `requiredChecks`.
T002 decodes them with the rest of the catalog. A profile checkId that is
absent from the catalog, or a closed parameter object that fails that
check's schema, fails catalog decode. No campaign starts on a catalog that
does not decode.

| `profileId` | Closed mandatory checks | Open slots |
| --- | --- | --- |
| `hygiene` | `git.diff-check` `{}` | none |
| `web-frontend` | `git.diff-check` `{}`; `web.typecheck` `{ "project": "web" }`; `web.vitest` `{ "project": "web", "suite": "unit" }` | none |
| `web-frontend-a11y` | the closed `web-frontend` checks, plus `web.vitest` `{ "project": "web", "suite": "a11y" }` | none |
| `rust-backend` | `git.diff-check` `{}` | one or more `cargo.test`, parameters supplied by the assignment |
| `contracts` | `git.diff-check` `{}`; `contracts.verify-generated` `{}` | none |
| `policy` | `git.diff-check` `{}`; `policy.verify` `{}`; `policy.unittest` `{}` | none |
| `orchestrator` | `git.diff-check` `{}`; `orchestrator.typecheck` `{}`; `orchestrator.unit-test` `{}` | none |

`web-frontend-a11y` copies those closed checks by value. It is not a live
reference the contract or the assignment can narrow.

`web.playwright`, `cargo.fmt-check`, `cargo.check`, `cargo.clippy`, and
`cargo.workspace-test` stay catalog checks. They are not admission floors. A
path family or a later additive request may still require them. They cannot
stand in for an omitted floor check. `orchestrator.unit-test` is an admission
floor of profile `orchestrator`, not only a path-family add.

Path-family selection remains. The family table is catalog data, covered by
`catalogDigest`, and trusted code evaluates it at validation time after a
candidate snapshot exists. A changed path can add a catalog `checkId` that
the task contract did not list. The added check uses the same parameter
schema, the same direct argv, and the same runner authority. It cannot
introduce an npm string or any command that was not in the frozen catalog.
A family rule that names an unknown `checkId` fails preflight even when no
task lists it. A family gate does not satisfy an admission obligation and
cannot clear `check_omitted`. Admission does not read the candidate diff.

The predicates match today's `selectRequiredGates` path tests. The selected
identities are the checkIds above.

| Path predicate | Selected checkIds |
| --- | --- |
| Path is `.agent`, is under `.agent/`, is `scripts/verify-agent-policies.py`, or starts with `scripts/tests/test_verify_agent_policies` | `policy.verify` only. Today's selector does not add `policy.unittest` on this predicate. The `policy` admission profile still requires `policy.unittest`. |
| Path is `agent-orchestration` or is under `agent-orchestration/` | `orchestrator.typecheck` and `orchestrator.unit-test`. Today's selector adds only `npm --prefix agent-orchestration run typecheck`. New-authority selection adds both direct checks, so an orchestrator change cannot drop the unit-test gate. |
| Path starts with `contracts/`, contains `typespec`, or starts with `scripts/contracts/` | `contracts.verify-generated` |
| `repositoryKey` is `lewo` and `touchesLewoBackendRustFamily` is true for the path | `cargo.fmt-check`, `cargo.check`, `cargo.clippy`, `cargo.workspace-test` |
| A textual change is present and the task is not documentation-only | `git.diff-check` |

`docker compose build app`, `bash deploy/scripts/record-image-digest.sh`, and
`bash deploy/scripts/smoke-local.sh --up` stay on the legacy resolver. They
are not new-authority checkIds and not rows in this family table. This
feature does not open deploy or smoke gates. A new-authority contract that
names one of those strings is `check_unknown`.

Legacy replay without `verification-contracts-v1` keeps today's selector,
including the npm orchestrator typecheck identity and the omission of
`orchestrator.unit-test` from that path family. It does not select
`cargo.check` under a new id; it keeps the existing cargo command strings.

## Command-identity migration off npm

`GATE_CATALOG` in `agent-orchestration/src/validation/gates.ts` labels both
of these as family gates:

- `npm --prefix agent-orchestration run typecheck`, script body `tsc -p tsconfig.json --noEmit`;
- `npm --prefix agent-orchestration run test:unit`, script body `tsc -p tsconfig.test.json && node --test dist-test/test/*.test.js`.

A new-authority catalog cannot keep those argv and also reject npm argv.
The migration is the identity, not a second npm form:

- `orchestrator.typecheck` runs `node` from toolchain `orchestrator-node` on the `typescript` package bin recorded in the trusted `agent-orchestration/package-lock.json`, with arguments `-p`, `agent-orchestration/tsconfig.json`, `--noEmit`. `npm` is not in the argv. The config file is resolved from the repository root, which is the same project the script selects when npm's prefix is `agent-orchestration`.
- `orchestrator.unit-test` is two argv arrays, run in order, stopped when the first status is non-zero. There is no shell and no `&&`. The first array is that same trusted `tsc` entry with arguments `-p`, `agent-orchestration/tsconfig.test.json`. The second is toolchain `node` with arguments `-r`, the trusted discovery-seal module, `--test`, `--test-isolation=process`, `--test-reporter` set to that same seal module, then `agent-orchestration/dist-test/test/*.test.js`. The seal path is supervisor-owned, not a contract parameter and not a candidate file. Its top-level sets the discovery descriptor close-on-exec before any later module. Node's test-runner glob interprets the pattern. `*` does not cross a directory boundary, so `integration/` and `replay/` stay outside the unit gate, matching the current shell glob. The pattern is catalog-constant. It is not expanded by a shell. `--test-isolation=process` keeps test bodies out of the process that writes the discovery record.
- New-authority evidence records those argv arrays as `commandIdentity`. It does not record the npm strings.
- `agent-orchestration/package.json` and `agent-orchestration/package-lock.json` are runner authority for both checks. A candidate edit is `runner_authority_mutated`. Execution does not read `scripts.typecheck` or `scripts.test:unit` from the candidate.
- Config paths are `agent-orchestration/tsconfig.json` and, for the unit check, `agent-orchestration/tsconfig.test.json` (it extends the first). Files under `agent-orchestration/test/` are snapshot content: they are the tests, they may differ, and they execute only inside the sandbox. A candidate edit to either tsconfig, including a `compilerOptions.plugins` entry, is `runner_authority_mutated`.

`policy.verify`, `policy.unittest`, `git.diff-check`, and the four Cargo
family commands already have direct argv. Their new-authority argv stays
those exact tokens. No npm migration applies to them.

## Runner configuration and spawned commands

Directly naming `vitest`, `playwright`, `vue-tsc`, or `tsc` does not make the
files those tools load trusted. Runner authority for each check is frozen in
the catalog at `sourceRevision` and covered by `catalogDigest`.

Resolution rules:

- The Node or Cargo binary comes only from the toolchain pin, outside the candidate tree.
- A package bin (`vitest`, `playwright`, `vite`, `vue-tsc`, `tsc`) is the entry path in the trusted lockfile. Trusted code materializes that package from the trusted lockfile bytes. The candidate's `node_modules` and `node_modules/.bin` shims are not on `PATH` and are not executed.
- `configPaths` and `configDependencies` are a closed repo-relative list. Catalog bind records them by a static import and `extends` walk over the trusted revision. A walk that cannot resolve a relative import fails catalog decode. The list is not recomputed from the candidate tree.
- Before spawn, every path in the list is compared with the candidate snapshot. Any byte difference is `runner_authority_mutated`. The check does not spawn. Config-evaluation then loads a materialized copy of the trusted bytes, not the candidate file.
- `spawnedCommands` is a list of argv arrays. Empty means config evaluation and the runner must not start a child whose command comes from repository source. Catalog decode walks the trusted config closure for `child_process`, `npm`, `npx`, `pnpm`, `yarn`, and shell metacharacters in command strings. A hit that is not exactly a `spawnedCommands` array fails catalog decode with `runner_spawn_untrusted`, except the two closed cases below. The indexed `web/playwright.config.ts` `webServer.command` of `npm run dev` is accepted only as `ignoredProductSpawn`: the materialized config deletes `webServer`, and that string is not executed. Any other command string in that file, or an implementation that would execute `npm run dev`, is `runner_spawn_untrusted`. The pinned `scripts/contracts/verify-generated.sh` may contain its current `npm ci`, `npm run check`, and `npm run generate` calls only against the two pinned contract package directories. Those calls are not catalog argv and are not parameters. Inside the sandbox, `npm ci` resolves only through the offline cache in the validation sandbox section. That exception is not permission to use the host registry, host `HOME`, or host `.git`. A candidate edit to the script or to those manifests does not run.
- A path the closed set marks absent (no file at the trusted revision) fails closed if the candidate creates it. That covers new Cargo config and a new `web/vitest.config.ts`.

Indexed closures this catalog must contain. T002 stores the exhaustive walk;
the rows below are the minimum repository files the walk has to include.
Lockfile packages named here are runner pins, not candidate source.

| Check | `configPaths` and repository `configDependencies` | `spawnedCommands` |
| --- | --- | --- |
| `web.vitest` | `web/vite.config.ts` (Vitest loads it through `vitest/config`; there is no `web/vitest.config.ts`). Static repository imports: `web/vite-playwright-origin.ts`, `web/hashed-static-shell-service-worker.ts`, `web/src/app/register_service_worker.ts`. Package pins include `vitest`, `vite`, and `@vitejs/plugin-vue` from `web/package-lock.json`. `web/package.json` is a pin. It has no `vitest` key today; adding one is a new config path. | Empty. The unit, a11y, and contract roots come from the catalog, not from a candidate `test.include`. |
| `web.playwright` | `web/playwright.config.ts` and `web/vite-playwright-origin.ts`. The Vite spawn also uses the `web.vitest` config closure. Package pins include `@playwright/test` and `vite` from `web/package-lock.json`. `web/package.json` is a pin. | One array: toolchain `node` on the trusted `vite` bin, `--config` pointed at the materialized trusted `web/vite.config.ts`. No shell. |
| `web.typecheck` | `web/tsconfig.json`. It has no `extends`. Sources matched by `include` are the typecheck subject, not config dependencies, except `web/tsconfig.json` itself. `web/package.json` and the `vue-tsc` lockfile entry are pins. | Empty. |
| `orchestrator.typecheck` | `agent-orchestration/tsconfig.json`. Package pins are `agent-orchestration/package.json`, its lockfile, and the `typescript` bin. | Empty. |
| `orchestrator.unit-test` | `agent-orchestration/tsconfig.test.json` and `agent-orchestration/tsconfig.json`. Same package pins. | Empty. The `node --test` argv is the check's own catalog argv, not a config spawn. |
| `cargo.test`, `cargo.fmt-check`, `cargo.check`, `cargo.clippy`, `cargo.workspace-test` | `rust-toolchain.toml`. `backend/rustfmt.toml` exists and is a byte pin for `cargo.fmt-check`. These paths are absent at the trusted revision and must stay absent: `.cargo/config.toml`, `.cargo/config`, `backend/.cargo/config.toml`, `backend/.cargo/config`, `backend/rust-toolchain.toml`, `backend/clippy.toml`. | Empty. `RUSTC_WRAPPER` and `CARGO_BUILD_RUSTC_WRAPPER` are not passed in. Crate `build.rs` programs are snapshot content and run only inside the sandbox. |
| `contracts.verify-generated` | The bash script and the four package manifests named in the check table. | Empty at the catalog layer. The pinned script's npm invocations are allowed only while those manifests byte-match the trusted revision and only against the offline cache. They are not a contract parameter. |
| `policy.verify`, `policy.unittest` | The single script or module path in the argv. | Empty. |

`web.playwright` must not execute the indexed `webServer.command` of
`npm run dev`. Trusted code inside the sandbox starts the catalog Vite argv
with `execFile` (no shell). It then starts Playwright with `execFile` on the
trusted Playwright bin. The materialized Playwright config is the trusted
`web/playwright.config.ts` bytes with the `webServer` key removed, so
Playwright does not start a server and does not pass a command string to a
shell. The product string `npm run dev` is recorded as `ignoredProductSpawn`.
It is not authority. Catalog decode fails with `runner_spawn_untrusted` when
the executed child argv contains `npm`, `npx`, or a shell, or when the
materialized config still carries `webServer`. A candidate edit to
`web/playwright.config.ts`, including a replacement of `webServer.command`,
is `runner_authority_mutated` and does not spawn.

The same overlay rule fixes discovery isolation without editing the
candidate. On the materialized trusted Vitest config, the supervisor sets
`test.pool` to `forks`, sets the only reporter to the trusted discovery
seal module, and removes `globalSetup`, `globalTeardown`, and any pool mode
that runs tests in the parent or continues a `fork` in the parent address
space. Vitest `forks` qualifies because it execs a new Node worker.
`FD_CLOEXEC` does not close a descriptor across `fork` alone, so a pool
that keeps the parent address space is not used. On the materialized
Playwright config, in addition to removing `webServer`, the supervisor sets
the only reporter to that same trusted module and removes parent-process
`globalSetup` and `globalTeardown`. The overlay is catalog data. A candidate
edit to the underlying file is still `runner_authority_mutated`. If the
overlay cannot be applied, the check does not spawn and is
`discovery_unproven`.

A task that must change a runner-authority path cannot satisfy the check by
editing that path in the candidate. The campaign has to be bound to a later
trusted revision whose catalog digest covers the new bytes. That is a new
binding, not an executor amendment of `requiredChecks`.

## Validation sandbox

Runner pins and an immutable snapshot do not confine code the runner
executes. Cargo tests, crate build scripts, Vitest, Playwright, the Vite
server, `tsc`, `vue-tsc`, `node --test`, and the pinned policy and contract
scripts all run candidate or repository programs. `buildValidationChildEnvironment`
strips a short credential list and `NODE_OPTIONS`, and it still forwards
`HOME`, `TMPDIR`, and the worker `PATH`. That is not a sandbox. New-authority
checks with `sandbox: required` run under the boundary below. T004 implements
it. This task only specifies it.

Substrate is `bwrap`, the same executable the provider sandbox already
requires (`BUBBLEWRAP_EXECUTABLE`). If `bwrap` is missing or not executable,
preflight fails with `sandbox_unavailable` before any executor starts. A
later spawn that cannot enter the sandbox fails the gate the same way. The
result is not `passed`, and it is not a model correction.

Mounts, all chosen by trusted code:

- The candidate snapshot is a read-only bind, except a sandbox-private writable directory for gates whose `allowedMutationPaths` is non-empty or that must emit build output (`orchestrator.unit-test` writes `agent-orchestration/dist-test/`; Cargo writes its target directory). Those writes stay inside the sandbox. They are not the worker home, the Git object store, the campaign continuation store, or the host temp directory. `contracts.verify-generated` does not use this mount. It uses the private workspace, stripped baseline, and offline cache below. The host Git object store is not mounted for that gate either.
- Trusted toolchain binaries, the materialized lockfile packages, and the materialized config closure are read-only binds from outside the candidate tree.
- The sandbox `/tmp` is a fresh private tmpfs. Host `HOME`, host `TMPDIR`, `~/.ssh`, `~/.config`, credential files, the worker storage root, Temporal data, the Docker socket, and SSH agent sockets are not mounted.
- No mount of the candidate `node_modules/.bin`.

Environment inside the sandbox is only `PATH` (the toolchain bind), `LANG`,
`LC_ALL`, `CI=1`, `GIT_TERMINAL_PROMPT=0`, and a sandbox-private empty
`HOME`. It does not include worker `HOME` or `TMPDIR`, `NODE_OPTIONS`,
`NODE_PATH`, a host npmrc, `TEMPORAL_*`, `LEWO_*`, `SSH_AUTH_SOCK`,
`DOCKER_HOST`, or API keys. The parent environment is not inherited and then
filtered. The child starts from this list. `contracts.verify-generated` adds
only the supervisor-set Git and npm variables in the contracts workspace
section. Those values are literals the supervisor writes. They are not copied
from the parent environment.

Process and network:

- `--unshare-user`, `--unshare-pid`, and `--die-with-parent`.
- `--unshare-net` by default, so the child has no host route.
- `web.playwright` uses a private network namespace with loopback only, so the catalog Vite process and Playwright share loopback and still have no host route. Host network is not shared. `reuseExistingServer` is not used.
- `contracts.verify-generated` keeps `--unshare-net`. It does not gain a host route. `npm ci` cannot reach a registry.

### Contracts gate workspace

`contracts.verify-generated` stays `sandbox: required`. The pinned script is
still the catalog argv, and its bytes stay the trusted revision of
`scripts/contracts/verify-generated.sh`. That script installs both contract
projects from their lockfiles, runs `npm run check`, deletes and regenerates
each `generated/` tree, compares that tree with Git HEAD (unstaged, staged,
and untracked under `generated/`), then repeats install, check, and generate
in a temporary copy and compares relative paths and byte hashes. The sandbox
does not delete or replace those checks. It supplies the writable workspace,
trusted baseline, and pinned offline dependencies the script already needs.

Writable workspace. Before the script starts, the supervisor copies the
candidate snapshot into a sandbox-private tmpfs and makes that tmpfs the
script's repository root. The host worktree is not mounted read-write and is
not the copy's backing store. Writes the script already performs stay in the
tmpfs and are discarded when the gate exits: `node_modules/` under both
contract projects, both `generated/` trees, and `mktemp` directories under
the sandbox `/tmp`. `allowedMutationPaths` for this check names only the two
generated trees, and only as paths inside this workspace:

- `specs/001-language-profile-onboarding/contracts/generated`
- `specs/004-registration-account-policy/contracts/generated`

`node_modules/` is install scratch in the same discarded workspace. It is not
a host mutation and not a baseline path. A write that escapes the tmpfs is
not `passed`.

Trusted baseline. Outside the sandbox, the supervisor builds a minimal Git
directory for the snapshot's measured HEAD. It copies that commit, the
objects required to read it, and a byte copy of the snapshot index. The
directory has no remotes, no hooks, no credentials, and no host `.git/config`.
It is read-only bind-mounted at the workspace `.git`. The host object store
is not mounted. The gate sets `GIT_OPTIONAL_LOCKS=0` so `git diff`,
`git diff --cached`, and `git ls-files` can use that read-only directory.
If the baseline cannot be built or a required object is missing, the script
does not spawn. The result is `baseline_unavailable`, not `passed`, and not
a fallback that mounts the host `.git`.

Pinned offline dependencies. The supervisor materializes an npm cache from
the two trusted lockfiles,
`specs/001-language-profile-onboarding/contracts/package-lock.json` and
`specs/004-registration-account-policy/contracts/package-lock.json`, before
spawn. The cache lives outside the candidate tree. The sandbox receives a
private writable copy seeded from that cache. The host user cache is not
mounted. This gate's environment adds only these supervisor-set keys:
`npm_config_offline=true`, `npm_config_cache` pointed at the private copy,
`npm_config_ignore_scripts=true`, `npm_config_audit=false`,
`npm_config_fund=false`, `npm_config_update_notifier=false`,
`npm_config_userconfig=/dev/null`, and `npm_config_globalconfig=/dev/null`.
`npm ci` inside the pinned script then installs only from that cache.
`npm run check` and `npm run generate` still run the pinned `tsp compile`
bodies. A missing tarball or an integrity mismatch fails the gate as
`dependency_cache_unavailable`. The sandbox does not open a host route and
does not retry online. `PATH` for this gate is the `web-node` toolchain
(Node `24.18.0`) plus the trusted `bash`, `git`, `rsync`, `cp`, `sha256sum`,
`cmp`, `diff`, `find`, and `mktemp` binaries. Empty `HOME` stays empty, so
nvm and `~/.npmrc` are not consulted. `node -v` on that `PATH` is the
script's `v24.18.0` pin for the account-policy project.

These three mounts are not available to any other check. They are not a way
to mount host `HOME`, host `.git`, the host npm cache, or a network namespace.
A later path-family selection of `contracts.verify-generated` uses this same
workspace, baseline, and offline cache. A missing cache or baseline is the
same fail-closed result. It does not open the network and does not call
`admitCorrection`.

A passed new-authority gate with `sandbox: required` includes
`sandbox: "bubblewrap"` on the evidence record and the inner catalog argv
that was executed. A record that lacks that attestation, or whose inner argv
differs from the catalog argv, is not `passed`.

`git.diff-check` does not execute candidate programs and stays
`sandbox: not_applicable`. It does not become a way to run repository code.

Histories without `verification-contracts-v1` keep today's unsandboxed
validation child. Replay must not wrap those gates in `bwrap` and must not
fail them for `sandbox_unavailable`. The paused feature 006 snapshot is not
re-run under this sandbox.

## Admission obligation assignment

Schema `verification-obligation-assignment/1`. One document for the bound
plan. The locator is campaign input, not a path invented at validation time.
Bytes are read from the trusted revision. Bytes in the candidate worktree are
ignored.

Campaign binding, required whenever catalog authority is bound:

```text
obligationAuthority = {
  schemaVersion: "verification-obligation-binding/1",
  sourceRevision,          // full Git commit, same trust class as the catalog
  locator,                 // repo-relative assignment file
  assignmentDigest         // sha256 of the exact bytes at that revision
}
```

A new-authority campaign that omits this binding fails preflight with
`obligation_assignment_missing` before any executor starts. A digest mismatch
fails with `obligation_digest_mismatch`. A later commit that edits the
assignment does not retarget a campaign that already recorded
`assignmentDigest`.

Canonical shape:

```json
{
  "schemaVersion": "verification-obligation-assignment/1",
  "assignments": [
    {
      "taskKey": "t003",
      "profileIds": ["web-frontend"]
    },
    {
      "taskKey": "t002",
      "profileIds": ["rust-backend"],
      "boundChecks": [
        {
          "checkId": "cargo.test",
          "parameters": {
            "package": "account_policy",
            "filter": "isolated_document_origin"
          }
        }
      ]
    }
  ]
}
```

Rules:

- `assignments` has exactly one row per task in the bound plan. Duplicate
  `taskKey` values are rejected. A plan task with no row is
  `obligation_unassigned`. A row whose `taskKey` is not in the plan is
  `obligation_task_unknown`. No executor starts in either case.
- `profileIds` is a non-empty array of catalog `profileId` values. Order does
  not matter. Duplicates are rejected. An unknown id is
  `obligation_profile_unknown`. The mandatory set is the union of those
  profiles. This is how one task can be both web and Rust without a
  combinatorial profile table. The T003-like cases bind `web-frontend` alone.
- A closed profile entry contributes its exact `checkId` and canonical
  parameters. The assignment cannot replace those parameters.
- An open slot contributes nothing until the assignment supplies one or more
  `boundChecks` for that `checkId`. Zero instances is `check_omitted` with
  `binding` `missing`. Each supplied object must match the catalog parameter
  schema and the safety grammar.
- `boundChecks` may appear only on a row whose selected profiles have at least
  one open slot, and every entry's `checkId` must be one of those open slots.
  Any `boundChecks` array on a closed profile such as `web-frontend`, including
  an array that tries to restate or weaken `web.vitest`, is
  `assignment_binding_forbidden`. On a row that does have an open slot, a
  `checkId` outside that slot is `assignment_check_outside_profile`. Neither
  code starts an executor, and neither lets the contract omit the closed
  checks.
- The assignment has no argv, no shell, and no script name. It does not embed
  the contract and does not copy `requiredChecks`.

Canonical parameters are UTF-8 JSON with recursively sorted object keys and
no insignificant whitespace. The same encoding defines contract-digest
parameter identity and obligation equality. Key order in the source file is
not a difference.

The assignment is reviewed plan input. Preflight does not infer a profile
from the words "frontend", "accessible", or "add focused tests", and it does
not infer one from which checks the contract already lists. A wrong profile
on the frozen assignment is a bad trusted binding, visible in
`assignmentDigest`. It is not repaired by the executor, by instruction
parsing, or by a later path family. What preflight does enforce is the
comparison: for the profile that was frozen, the contract lists every
mandatory check with equal parameters, or the executor does not start.

Feature 006's paused T003 has no assignment. This feature does not invent
one for that history. A new campaign that rebinds an equivalent task, which
T008 may describe and must not perform by rewriting the paused snapshot,
binds `web-frontend-a11y` when the accepted task is an accessible frontend
change. The executable cases in this design bind `web-frontend` unless a
case says otherwise, so the omitted-check behavior does not depend on
accessibility prose.

## All-task preflight

Today's adopt preflight probes the next eligible task only. That is how a
plan can pass preflight on T002's Cargo declarations and still enter T003
with no web authority.

Verification-contract campaigns run an all-task preflight after the existing
plan and baseline bind, and before workspace creation or model invocation.
The preflight loads the frozen catalog, the frozen obligation assignment, and
every task contract from the trusted revision. It does not read those bytes
from the candidate worktree and it does not inspect a diff. For every task
in the bound plan, not only the next eligible task, it checks:

1. `obligationAuthority` is present and `assignmentDigest` matches the bytes
   at the trusted revision;
2. the assignment has exactly one row for that `taskKey`, `profileIds`
   resolve in the catalog, and `boundChecks` obey the closed-versus-open
   rules above;
3. the mandatory set is built only from those profiles and bindings;
4. a `task-verification-contract/1` document exists for that `taskKey` and
   does not carry a profile or argv;
5. every listed `checkId` exists in the frozen catalog and every listed
   parameter object matches that entry's schema and the safety grammar;
6. every mandatory check appears in `requiredChecks` with canonically equal
   parameters. A listed check with the same `checkId` and different
   parameters does not cover the obligation. `web.vitest` suite `unit` does
   not cover a mandated suite `a11y`, and `git.diff-check` does not cover
   `web.typecheck` or `web.vitest`;
7. every `toolchainId` required by the union of listed and mandatory checks
   is present at the pinned version on this worker;
8. every `runnerAuthority` path named by that union exists at the trusted
   revision when the catalog says it exists, and is absent when the catalog
   says it is absent;
9. `bwrap` is executable on this worker when any listed or mandated check
   has `sandbox: required`;
10. when that union includes `contracts.verify-generated`, the worker already
    holds an offline npm cache whose integrity matches the two trusted
    contract lockfiles. This check does not need a candidate snapshot. A
    missing cache is `dependency_cache_unavailable`.

Failure is a preflight error. No `RunTaskWorkflow` starts. `admitCorrection`
is not called. The diagnostic lists each task key, each failing check, and a
stable reason code. An omitted check names `profileId`, `checkId`, and the
canonical parameters. One diagnostic is emitted per omitted check, not only
the first.

```json
{
  "taskKey": "t003",
  "reason": "check_omitted",
  "profileId": "web-frontend",
  "checkId": "web.vitest",
  "parameters": { "project": "web", "suite": "unit" }
}
```

An open slot with no binding uses the same code and `"binding": "missing"`
instead of a parameters object. `check_omitted` is not `check_unknown`: the
check exists in the catalog and is resolvable. The contract simply does not
list it, or lists it with unequal parameters, while the listed checks may
themselves be schema-valid.

| Code | Meaning |
| --- | --- |
| `contract_missing` | New-authority campaign, task has no contract. |
| `check_unknown` | A listed `checkId` is not in the frozen catalog. |
| `check_omitted` | The frozen profile requires a check the contract does not cover. |
| `parameters_invalid` | A listed parameter object fails the schema or safety grammar. |
| `toolchain_unavailable` | Pinned toolchain missing. |
| `sandbox_unavailable` | A required check needs `bwrap` and it is missing or not executable. |
| `dependency_cache_unavailable` | `contracts.verify-generated` is in the union and the offline cache for the two trusted lockfiles is missing or fails integrity. |
| `runner_pin_missing` | A catalog runner-authority path is missing, or a path the catalog requires to be absent is present, at the trusted revision. |
| `runner_spawn_untrusted` | Catalog decode found an npm argv, a shell spawn, or a config command outside `spawnedCommands`. |
| `catalog_digest_mismatch` | Catalog bytes at the revision do not match the binding. |
| `obligation_assignment_missing` | New-authority campaign has no obligation binding. |
| `obligation_digest_mismatch` | Assignment bytes do not match the binding. |
| `obligation_unassigned` | A plan task has no assignment row. |
| `obligation_task_unknown` | An assignment row names a task outside the plan. |
| `obligation_profile_unknown` | `profileId` is not in the frozen catalog. |
| `assignment_binding_forbidden` | `boundChecks` appears on a closed profile, or restates a closed check. |
| `assignment_check_outside_profile` | A binding names a check that is not an open slot of the selected profiles. |

`toolchain_unavailable`, `sandbox_unavailable`, and `dependency_cache_unavailable` are environment blockers. The others are plan,
catalog, or assignment defects. None of them are correction loops. A
schema-valid contract that contains only `git.diff-check` does not admit a
task whose frozen profile is `web-frontend`.

Preflight does not predict the candidate diff. Diff-selected family gates are
checked later, at validation, and any family gate they add must already have
been proven present in the catalog during this preflight (the catalog's family
table is part of the catalog digest). A family rule that names an unknown
`checkId` fails preflight even if no task lists it. Those later gates are not
the admission comparison and cannot waive `check_omitted`.

The existing next-task command-string probe remains for campaigns that did not
bind catalog authority. New-authority campaigns use obligation coverage plus
contract resolution instead of that string probe. They do not run both and
union the results in a way that lets a legacy string widen the catalog or
satisfy a missing profile check.

Before each child task starts, the workflow re-resolves that task's contract
against the same frozen catalog digest, assignment digest, and mandatory set.
A mismatch with the preflight binding, or a contract that no longer covers
the mandatory set, fails the task closed with `obligation_coverage_lost` when
coverage was lost after admission. It does not re-read the worktree copy and
it does not start a correction because a web check is absent.

## Evidence binding and discovery proof

T004 implements this. The design constraints are:

Trusted validation runs against the immutable candidate snapshot already
measured for the attempt. Each executed gate record keeps today's fields
(`id`, `commandIdentity`, `argv`, exit status, bounded log binding) and gains:

- `contractDigest` of the task contract used for selection;
- `catalogDigest` of the campaign binding;
- `assignmentDigest` of the obligation binding used to admit the task;
- `toolchainId` and the observed toolchain version string;
- when `discovery` is `required`, the accepted `verification-discovery-proof/1` record. `selectedCaseCount` is the integer in that record and has no other source;
- `sandbox` set to `bubblewrap` when the check requires it, and the inner argv that `execFile` ran, which must equal the catalog argv;
- `ignoredProductSpawn` when a product command string was deliberately not executed, including Playwright's `npm run dev`.

Checks with `sandbox: required` run under the validation sandbox. The recorded
argv is the catalog argv, not an npm wrapper and not a shell. A `passed`
classification additionally requires the sandbox attestation for those checks
and requires that no runner-authority path in the candidate differs from the
trusted revision. `runner_authority_mutated` does not spawn.

`selectedCaseCount` is not read from the gate's stdout or stderr. Those
streams are untrusted logs. Candidate tests, build scripts, and reporter
text share them with the runner, so a closed parser cannot tell which
process wrote a matching line. A line that matches a Cargo, Vitest,
Playwright, or `node --test` summary is not a count. No parser, shell
pipeline, or model reads those logs for discovery. There is no stdout
fallback.

Authenticated proof is one record, schema
`verification-discovery-proof/1`, written by the trusted runner parent and
accepted only by the validation supervisor:

```json
{
  "schemaVersion": "verification-discovery-proof/1",
  "checkId": "web.vitest",
  "producer": "runner-parent",
  "selectedCaseCount": 1
}
```

The supervisor creates an `AF_UNIX` `SOCK_SEQPACKET` socket in a directory
it owns, outside the candidate snapshot, and bind-mounts only that directory
at `/run/lewo-discovery`. `SOCK_STREAM` is not used. A stream `recvmsg` can
coalesce bytes from more than one send, and the ancillary credentials on
that buffer do not name the writer of each byte. One `recvmsg` on the
seqpacket socket is one message and one sender. The supervisor sets
`SO_PASSCRED` on the listening socket and again on the accepted socket
before any `recvmsg`. A receive without `SCM_CREDENTIALS`, or with
`MSG_CTRUNC`, is not a record.

The sandbox entry starts as the trusted discovery adapter. The adapter is
orchestrator code on a read-only bind. It is not a repository file and not
candidate bytes. It connects to the socket, `dup2`s the connection onto
reserved fd 253, and unmounts `/run/lewo-discovery`. Fd 253 is a catalog
constant inside the trusted adapter. It is not an environment variable, not
an argv token, and not placed on runner stdio. After the unmount, candidate
code has no path back to the socket directory. The adapter then reads one
ack byte on fd 253 and does not `execve` until that byte arrives.

`--unshare-pid` makes the `bwrap --json-status-fd` `child-pid` the sandbox
init, pid 1 inside the new pid namespace, numbered in the supervisor's pid
namespace. That init is not the writer. The discovery adapter is the single
child of that init. The supervisor reads
`/proc/<child-pid>/task/<child-pid>/children`, which lists child pids in
the supervisor's pid namespace. It waits until that list is exactly one
pid and `/proc/<that-pid>/exe` is the trusted adapter, or until the
sandbox exits. The moment before the adapter process exists is not a
failed latch. A second child of the init, any other executable, or exit
before that observation is `discovery_unproven`. It then accepts one
connection and requires `SO_PEERCRED`, read once at accept, to
name that same pid. That value identifies the process that called
`connect`. It does not identify a later writer: it stays the connector for
the life of the socket, including after another process inherits the
descriptor and sends. The supervisor then writes the one ack byte. If the
child list, the adapter inode, or the connector does not match, it writes
no ack, the adapter does not exec, and the gate is `discovery_unproven`.

`execve` does not change the latched pid. `fork` and `posix_spawn` do.
Each discovery message is one `sendmsg`. The supervisor accepts it only
when `recvmsg` returns `SCM_CREDENTIALS` whose pid, in the supervisor's
pid namespace, equals the latched writer. The kernel attaches those
credentials from the process that called `sendmsg` or `write`, including
a process that inherited the already-connected socket. When the sender
supplies `SCM_CREDENTIALS` itself, the kernel allows the pid only when it
is that sender's own thread-group id, unless the sender has
`CAP_SYS_ADMIN`. The adapter drops every capability and sets
`PR_SET_NO_NEW_PRIVS` before `execve`, so the runner and its workers do
not have that capability. A `sendmsg` that names another pid fails with
`EPERM` and produces no record. If the sender supplies no credentials,
`SO_PASSCRED` makes the kernel fill in the sender's own pid. A message
whose sending pid is not the latched writer is discarded, and any such
message fails the gate closed even if the entry also wrote a valid record.
`SO_PEERCRED` is not that check. A pid inside the JSON payload is not that
check. `SCM_CREDENTIALS` names a thread group, not a thread, so candidate
code on a thread of the writer would be the same pid. That is why the
runner configuration below refuses in-process workers.

Node, Vitest, and Playwright use one same-process `execve`, so the trusted
runner parent is the latched writer and can both inherit fd 253 and pass
the per-message check. The adapter leaves `FD_CLOEXEC` clear on fd 253
only. It sets `PR_SET_NO_NEW_PRIVS`, drops every capability, closes every
descriptor except stdin, stdout, stderr, and fd 253, and, after the ack
byte, `execve`s toolchain `node` with `-r` on the trusted discovery-seal
module ahead of the catalog runner tokens. Setting `FD_CLOEXEC` before
this `execve` would close fd 253 in the runner, so the parent would have
nothing to write. Spawning the runner as a child instead would give the
writer a different pid, and the supervisor would reject the record. The
`execve` is the inheritance path that keeps both the descriptor and the
latched pid. `FD_CLOEXEC` after the seal loads keeps ordinary workers from
inheriting fd 253. It is not the check that rejects a write. The
per-message credential rejects that write even when the descriptor was
inherited and `SO_PEERCRED` still names the entry.

The seal module is the runner's first JavaScript. Its top-level calls
`PR_SET_DUMPABLE` 0 and then sets `FD_CLOEXEC` on fd 253 before any later
module, worker, or candidate import. If fd 253 is not a connected unix
socket, the seal writes no record and the gate is `discovery_unproven`. `NO_NEW_PRIVS` keeps the empty
capability set across that `execve`, so a later worker cannot gain
`CAP_SYS_PTRACE`. The non-dumpable parent cannot be attached or opened
through `/proc/<pid>/fd` by a process without that capability. The same
module is the only reporter. It implements the reporter interface of the
runner that loaded it (`node:test`, Vitest, or Playwright). The
materialized trusted config forces process isolation so test
bodies run only in child processes: Vitest `pool: 'forks'` and not
`threads` or `vmThreads`, Playwright worker processes, and
`node --test --test-isolation=process` for `orchestrator.unit-test`. The
materialized config does not set `globalSetup`, `globalTeardown`, or a
parent-process setup file to a candidate path. Each worker is an `exec` of
a new process with stdio limited to stdin, stdout, and stderr. `FD_CLOEXEC`
drops fd 253 at that `exec`. A `fork` that continues in the parent address
space would keep fd 253, so that pool does not spawn. A mode that would run
candidate code in the runner parent, or that cannot set `FD_CLOEXEC` before
the first child, does not spawn and is `discovery_unproven`. The reporter
writes exactly one record to fd 253 from its in-memory selected count,
after those workers finish, then closes the fd.

Cargo cannot use that `execve`. Cargo would spawn crate `build.rs` programs
while holding the supervisor socket, and libtest runs the test body in the
same process as the harness. The sandbox entry therefore stays the trusted
Cargo parent. It sets `FD_CLOEXEC` and `PR_SET_DUMPABLE` 0 on itself before
any child, and it does not exec Cargo. It retains only `CAP_SYS_PTRACE`.
It writes the one discovery record itself after Cargo exits, so the
record's `SCM_CREDENTIALS` pid is still the latched writer.

The Cargo child gets no count channel. The entry `fork`s, and the child
calls `PTRACE_TRACEME` and stops. The entry sets `PTRACE_O_TRACEEXEC`,
`PTRACE_O_TRACEFORK`, `PTRACE_O_TRACEVFORK`, `PTRACE_O_TRACECLONE`, and
`PTRACE_O_EXITKILL` on that stop, then continues the child with
`PTRACE_SYSCALL` so the later `execve` stops at entry. Only then does
the child set `PR_SET_NO_NEW_PRIVS`, drop every capability, close every
descriptor except stdin, stdout, and stderr, and `execve` toolchain Cargo.
Fd 253 is already `FD_CLOEXEC` in the entry and is closed in the child
before that `execve`. No pipe write end is placed on a fixed fd. There is
no untraced window and no library spawn that could exec Cargo before the
options are set. If the entry cannot drop the child's capabilities, cannot
install the trace, or cannot keep fd 253 out of the child, Cargo does not
start and the gate is `discovery_unproven`. `build.rs`, rustc, and test
processes therefore cannot inherit the supervisor socket or a count pipe.
The entry stays non-dumpable and keeps `CAP_SYS_PTRACE`, so those
unprivileged descendants cannot attach to it or reopen fd 253 through
`/proc/<pid>/fd`.

Catalog argv for `cargo.test` and `cargo.workspace-test` still adds two
`execFile` tokens, `--config` and a Cargo config expression that sets
`target.'cfg(all())'.runner` to the absolute path of the trusted
target-runner adapter. That path has no shell metacharacters and is not
taken from the contract or the candidate tree. The pair is not a shell
command. This does not create `.cargo/config.toml`. A candidate Cargo
config file still fails closed as an absent-path violation.

The adapter submits a count on an abstract-namespace `AF_UNIX`
`SOCK_SEQPACKET` socket. The listen descriptor exists only in the entry,
has `FD_CLOEXEC`, and is not passed to Cargo. The entry sets `SO_PASSCRED`
on that listening socket and on the accepted socket before any `recvmsg`.
The name is a catalog constant in the sandbox network namespace created by
`--unshare-net`. It is not a filesystem path, is not mounted at
`/run/lewo-discovery`, and is not a secret. Connection is not acceptance.

Authorization is decided at `execve` or `execveat` entry, while
`/proc/<pid>/exe` is still the old image. `PTRACE_EVENT_EXEC` is too late:
that stop runs after the kernel has replaced the image, so it cannot show
the pre-exec inode. The entry traces syscall entry and exit and continues
every stop that is not one of these decisions. At syscall entry it records
three inodes: `fstat` of `/proc/<pid>/exe` (pre-exec), `fstat` of the path
pointer read from the tracee (the requested image), and the parent pid. It
promotes the pid only on syscall exit, and only when all three hold: the
pre-exec inode is the trusted toolchain Cargo binary, the requested inode
and the post-exec `/proc/<pid>/exe` inode are both the trusted
target-runner adapter, and the parent pid is the original Cargo pid the
entry spawned. The comparison is device and inode of the read-only trusted
binaries, not a path string. A `build.rs` exec of the adapter has a
pre-exec image that is not Cargo. A nested Cargo has a different pid, so
its child fails the parent-pid check. rustc and the test binary fail the
requested-image check. Those execs are not promoted. A connection from a
pid that is not yet promoted is held and not counted. If any descendant
runs outside the trace, the entry kills the tree and writes no record.

The authorized adapter reads the standard-harness descriptor table that
`test_main_static` would receive from the unstripped test executable
produced by toolchain `1.97.1`. It accepts an entry only when the
referenced symbol is a defined function in that same executable. It
applies the catalog filter, then sends one count message on the abstract
socket: the count, plus the device and inode of the test executable named
in its argv. The entry reads that message only when `SCM_CREDENTIALS` on
that `recvmsg` names an authorized pid and, at that moment,
`/proc/<pid>/exe` is still the adapter inode. `SO_PEERCRED` is not read
for this decision. A descendant that inherited the connected socket and
sends is a different sending pid, so the message is not a count even
though `SO_PEERCRED` still names the adapter that called `connect`. The
same pid after `execve` of the test image fails the inode check, because
`execve` keeps the pid and replaces the executable. A sender without
`CAP_SYS_ADMIN` cannot put another process's pid in `SCM_CREDENTIALS`;
that `sendmsg` fails with `EPERM`. The adapter does not have that
capability. Credential bytes inside the payload are ignored. The entry recomputes
the count from the test-executable path in that `execve` argv, which it
read at syscall entry, and accepts the message only when the integer, the
device, and the inode match that parse. It then deauthorizes the pid and acknowledges. The adapter sets
`FD_CLOEXEC` on its socket and only then execs the test binary, so the test
image does not receive the socket. A later connection from that pid fails
the adapter-inode check. Bytes from any other peer are discarded and are
not added. An unauthorized count message, a second message from one pid,
or a message that disagrees with the entry's parse fails the gate closed:
the entry writes no discovery record.

The count is not parsed from test stdout, including stdout produced under
`--nocapture`, and it is not a sum of integers read from a pipe Cargo
holds. A `harness = false` binary, a stripped binary, a missing descriptor
table, more than one plausible table, or a table the adapter cannot apply
the filter to produces no message. The adapter does not guess. Test
execution may still supply pass or fail status. It cannot supply the
count. After Cargo exits, the entry sums only the accepted authorized
counts and writes the one discovery record to fd 253.

The supervisor accepts the record only after the sandbox entry exits, and
only when all of the following hold: exactly one record, `schemaVersion`
`verification-discovery-proof/1`, `producer` `runner-parent`, `checkId`
equal to the gate, `selectedCaseCount` a non-negative integer, and
`SCM_CREDENTIALS` pid equal to the latched writer. The writer closes fd 253
before it exits. A missing record, extra bytes, a second record, a missing
or truncated credential, a sending pid other than the latched writer, or
`selectedCaseCount === 0` is `failed_domain` with reason
`discovery_unproven`, not `passed`. A message that fails the credential
check has that result even when `SO_PEERCRED` still names the latched
writer. Checks marked
`discovery: not_applicable` do not open the socket. `git diff --check`
stays in that class. `contracts.verify-generated` stays in that class. Its
result is the script exit status plus the sandbox attestation, not a
discovery record.

A `passed` classification requires every required gate to have status passed,
no unresolved required identity, discovery satisfied where required, no
runner-authority path differing from the trusted revision, and sandbox
attestation where the check requires it. Where discovery is required,
satisfied means the accepted record above with `selectedCaseCount > 0`.
Executor command text is not an input to that classification. Gate stdout
is not an input to that count.

Continuation import (`importContinuationValidation`) already refuses a pass
whose gate id, command identity, selection reason, or argv differs from the
live selection. New evidence fields join that equality check. An amendment
that changes `contractDigest`, `assignmentDigest`, or the selected gate set
cannot reuse the previous pass. The previous snapshot object stays
addressable; it is not rewritten.

Logs stay redacted. Toolchain records contain version strings only, never
tokens or environment dumps.

## Safe amendments

Two times a check can be missing, and they do not share a recovery path.

Admission omission is `check_omitted` from all-task preflight. No task
snapshot exists yet, `RunTaskWorkflow` has not started, and `admitCorrection`
must not run. The executor and the reviewer are not running, so a request
with `origin` `executor` or `reviewer` is `amendment_origin_rejected` and
starts nothing. The operator may submit one additive amendment that adds
only the omitted mandatory checks, with parameters canonically equal to the
frozen profile or to the frozen open-slot binding. The assignment, its
digest, and every `profileId` stay unchanged. Preflight then runs again
against that same assignment. The executor starts only if the repeated
preflight no longer reports `check_omitted` or any other admission failure.
An amendment that drops a mandated check, changes a profile, substitutes a
different suite, or adds argv is refused. Admission stays paused, and still
no executor starts. That pause does not invent a continuation snapshot and
does not attach this campaign to the feature 006 snapshot.

In-run discovery is a missing check found by the executor or the reviewer
after a preflight that already passed. The contract already covers the
frozen mandatory set. The new request asks for an additional catalog check
that the profile did not mandate, for example `web.playwright` or
`web.vitest` suite `a11y` when the assigned profile was `web-frontend` and
suite `unit` is already covered. It is not a shell command and not an
instruction to the validator to run reviewer prose. It is not a way to
repair `check_omitted`: if re-resolution finds the contract no longer covers
the assignment, the task pauses with `obligation_coverage_lost` and does not
start another model correction.

Schema `missing-check-request/1`:

```json
{
  "schemaVersion": "missing-check-request/1",
  "taskKey": "t003",
  "definitionDigest": "sha256:...",
  "contractDigest": "sha256:...",
  "catalogDigest": "sha256:...",
  "assignmentDigest": "sha256:...",
  "checkId": "web.playwright",
  "parameters": { "project": "web", "suite": "e2e" },
  "origin": "reviewer"
}
```

`origin` is `operator`, `executor`, or `reviewer`. `operator` is legal only
for the pre-start repair of `check_omitted` described above. `executor` and
`reviewer` are legal only after admission coverage has passed. The request
carries no argv. Trusted code accepts it only when all of the following hold:

- `checkId` and `parameters` resolve on the campaign-frozen catalog;
- `assignmentDigest` equals the campaign binding. A request that names a
  different assignment or a different profile is `amendment_profile_change`;
- the check is not already in the current contract under equal canonical
  parameters;
- the change is additive: the next contract's required set is a superset of
  the previous set and still a superset of the mandatory set;
- toolchain and runner pins still resolve;
- the request does not drop discovery, widen an enum, or replace a check
  with a weaker one.

The accepted result is an amendment record `verification-amendment/1` appended
to campaign state: previous `contractDigest`, next contract bytes and digest,
request digest, catalog digest, assignment digest, and origin. The historical
workflow events are not rewritten. A pre-start operator amendment is recorded
on the admission retry, which has no running history to rewrite. The next
validation uses the new contract and a fresh snapshot measurement. Prior
`passed` evidence is not imported. A pre-start amendment has no prior pass.

Anything else pauses with an actionable diagnosis and does not execute the
request. Before admission, the pause starts no workflow. After admission, the
pause keeps the current continuation snapshot. Reason codes:

| Code | When |
| --- | --- |
| `amendment_check_unknown` | `checkId` absent from the frozen catalog. |
| `amendment_parameters_invalid` | Parameters fail the catalog schema or safety grammar. |
| `amendment_not_additive` | Request would remove, replace, or weaken a required or mandated check. |
| `amendment_arbitrary_command` | Payload contains argv, shell, a script name, or any key outside the schema. |
| `amendment_toolchain_unavailable` | Catalog check is valid but the pin is missing. |
| `amendment_profile_change` | Request would change `profileIds` or `assignmentDigest`. |
| `amendment_origin_rejected` | `executor` or `reviewer` origin before admission, or `operator` origin after it. |
| `obligation_coverage_lost` | After admission, the contract no longer covers the frozen mandatory set. |

The pause does not mark the task complete, does not loosen the contract, and
does not start another correction attempt for the same request. Operator
resume does not inject a command. Changing the obligation assignment itself
is a new frozen binding (new campaign or a new trusted revision), not a model
message and not an amendment of `requiredChecks`.

There is no silent acceptance path. A missing check never becomes "not
required" because the catalog cannot represent it, and a mandated check never
becomes optional because the contract omitted it.

## Unchanged-review loop detection

`changes_required` still admits a correction when the candidate actually
changed. The new stop is only for a repeated identical blocking set on
unchanged code and unchanged trusted evidence.

A blocking-finding fingerprint is the sha256 of the canonical JSON array of
blocking findings. Each element includes `rule_id`, `category`, `severity`,
`blocking`, `file`, `line_start`, `line_end`, `problem`, `evidence`, and
`required_fix`. The reviewer-local `id` (`F001`, …) is excluded because it is
not part of the finding content. Sort is by that canonical encoding, not by
`id`.

An observation is the triple:

```text
(findingFingerprint, reviewedTreeRevision, validationEvidenceDigest)
```

`validationEvidenceDigest` is the digest of the trusted validation-result
binding for that review. When the attempt has no validation result (executor
blocked before validation), the third component is the continuation snapshot
digest and an explicit `validation=absent` marker. Executor command history
is not part of the triple.

Workflow state stores the previous observation for the current task attempt,
behind the patch below. The next `changes_required` verdict compares:

- identical triple → stop. Do not call `admitCorrection`. Do not start
  another model render;
- any component differs → genuine progress. Admit under the existing
  orchestration-policy correction budget. Reset the stored observation to
  the new triple.

The stop is the second observation of the same triple (the first is stored,
the immediate repeat stops). The bound is not configurable by the model.
Genuine progress does not count as a repeat, including a tree change that
still fails review, a new validation digest after an amendment, or a
different finding set. Those continue until the existing
`maxCorrectionAttempts` cap, which is unchanged.

The stop result is not `correction_limit` and not acceptance. It is a blocked
task result the campaign pauses on:

```text
kind: "unchanged_review_loop"
workflowBlockCode: "unchanged_review_loop"
pauseReason: "unchanged_review_loop"
```

The diagnosis records task key, definition digest, contract digest, the
triple, and the plain statement that another model pass would review the same
snapshot and the same evidence. `resumeAllowed` stays true only as today's
operator resume: workflow id only, no injected task, plan, or command. Resume
restores the same continuation snapshot. If the operator resumes without an
amendment or a new tree, the next identical review stops again. That is the
bound. The snapshot captured for the pause is not deleted and not rewritten.

Correction-limit behavior for real progress stays
`correction_limit_exceeded`. Implementations must not relabel a loop as a
budget exhaustion, and must not relabel budget exhaustion as a loop.

## Frozen campaigns and replay

Temporal histories that do not contain patch `verification-contracts-v1`
replay the current path: declarative v4 command derivation, path families in
`gates.ts` (including the npm orchestrator typecheck identity and without
adding `orchestrator.unit-test`), string preflight of the next task only,
unsandboxed validation children, correction admission with no finding
fingerprint, and the existing blocked-result union. Replay must not call the
new preflight, must not invent catalog, contract, or assignment digests, must
not synthesize a `web-frontend` profile, must not emit `check_omitted`, must
not rewrite historical npm argv into the direct orchestrator sequences, must
not require `bwrap` or emit `sandbox_unavailable`, must not require a
discovery socket, a stripped Git baseline, or an offline npm cache, must
not rewrite `contracts.verify-generated` into the workspace form, and must
not decode `unchanged_review_loop` on those histories.

New campaigns take the patch at start and record `catalogAuthority`,
`obligationAuthority`, and the contract-document digest in workflow input.
Those fields are absent on old inputs. Old orchestration policy versions
`1.0.0` through `1.4.0` stay replay-only. This feature does not change
`maxCorrectionAttempts` or the current start policy version.

`importContinuationValidation` and `canReuseTaskContinuationScope` keep their
current equality rules. New digest fields are compared only when the patch is
on and the scope carries them. A legacy continuation scope without contract
fields remains reusable under the old predicate. A new-authority scope that
is missing them fails closed.

The paused feature 006 campaign is legacy authority. Its T003 continuation
snapshot stays recoverable under the existing continuation rules (same task
key, definition digest, base revision, agent policy, tree revision). This
feature must not rewrite that history, must not inject web gates, an
obligation assignment, a sandbox, or a runner-authority comparison into it
during replay, and must not resume it. Giving
T003 a web contract and a `web-frontend-a11y` assignment is a new binding
with fresh validation, specified for the operator in T008, after T007 has
exercised a T003-like scenario on a new campaign. Silently treating the old
snapshot as if it had passed `web.vitest`, or as if preflight had compared
it with a profile, is forbidden.

Model confirmation, `LEWO_COMMIT_TARGET_REF`, independent review, commit
settlement, role isolation, and the closed production publication gates stay
as they are. No production deploy, remote push, VPS write, or Firebase change
is authorized by a contract, an amendment, or a loop pause.

## Safety invariants

1. A new-authority campaign has no executor start until every plan task has
   a frozen obligation assignment, the contract covers that assignment's
   mandatory set with canonically equal parameters, every listed and mandated
   check resolves on the frozen catalog, and every required toolchain pin is
   present. A schema-valid contract that lists only `git.diff-check` does not
   admit a task whose profile mandates a web check.
2. Catalog bytes, obligation-assignment bytes, and contract bytes that affect
   authority come from the trusted revision named by the campaign binding.
   The candidate worktree cannot change them.
3. No new-authority check executes argv that is not a catalog template plus
   schema-valid parameters. The executable and the config-evaluation modules
   come from the trusted revision. Shell, `npm`, `npm run`, `pnpm`, `yarn`,
   `npx`, and skill text are not new-authority templates. The only npm calls
   a new-authority check may perform are the pinned `npm ci`, `npm run check`,
   and `npm run generate` lines inside `scripts/contracts/verify-generated.sh`,
   against the pinned contract manifests, and only while those bytes match
   the trusted revision. Those `npm ci` calls run only inside the contracts
   workspace, with `npm_config_offline=true` and the private cache seeded
   from the trusted lockfiles. They do not use the host registry. Historical
   npm family argv remains only on the legacy resolver. Playwright does not
   execute `npm run dev`.
4. Snapshot edits to runner-authority paths do not run. That includes
   executable configuration, transitive config-evaluation dependencies,
   lockfile runner entries, package manifests the catalog pins, and a file
   the catalog requires to stay absent. They fail closed with
   `runner_authority_mutated`. Spawned commands that are not the catalog
   `spawnedCommands` arrays do not run.
5. Executor command history is never gate authority and never discovery proof.
   Gate stdout and stderr are never discovery proof, including a line that
   matches a runner summary. An integer written by candidate code on an
   inherited descriptor, a pipe, or a socket is not discovery proof.
6. A required-discovery check without exactly one authenticated
   runner-parent record, or with `selectedCaseCount === 0`, is not `passed`.
   The supervisor accepts that record only when `SCM_CREDENTIALS` on its
   `recvmsg` names the latched writer: the sandbox command, the one child
   of the `bwrap --json-status-fd` `child-pid`, not that init pid itself.
   `SO_PEERCRED` is the connector and is not this check. A write through
   the inherited connected socket by any other process is rejected, and
   that rejection stands even though `SO_PEERCRED` still names the
   connector. Node, Vitest, and Playwright keep the latched pid by one
   `execve` that leaves fd 253 open; the trusted seal sets `FD_CLOEXEC`
   before any worker, which stops ordinary inheritance and is not the
   authentication check. Cargo is not that `execve` and receives neither
   fd 253 nor a count pipe. Only a ptrace-authorized target-runner adapter
   can submit a Cargo count, and the entry accepts it only when the
   sending pid is that adapter. An inherited connection, an unauthorized
   sender, or a mismatched submission writes no record. A summary printed
   by candidate code does not create that record. If the proof channel is
   unavailable, the gate is `discovery_unproven` and is not `passed`.
7. An amendment is additive, catalog-resident, profile-preserving, and bound
   to fresh evidence, or admission or the task pauses with a typed reason.
   Acceptance is not loosened. `check_omitted` is not a model correction.
8. An identical blocking fingerprint with the same tree and the same trusted
   evidence stops the model loop and keeps the continuation snapshot.
9. A changed tree, changed trusted evidence, or changed finding set is
   progress and uses the existing correction budget.
10. Legacy histories replay without new gates, new pause reasons, new
    profiles, or new authority. The feature 006 snapshot is not rewritten
    and is not resumed by this feature.
11. Completion is still not inferred from Markdown checkboxes or from a
    provisional baseline marker.
12. Reports and gate logs contain no secrets, tokens, or raw personal data.
13. Admission obligations come from the frozen assignment and the catalog
    profiles it names. They are not derived from `requiredChecks`, instruction
    prose, executor command history, or the candidate diff. A path-family
    gate evaluated later cannot satisfy or waive an omitted admission check.
14. New-authority validation that executes candidate or repository programs
    runs inside the sandbox boundary. Worker secrets and host state outside
    the declared mounts are not visible to that code, and it cannot write the
    host outside the sandbox-private writable area. A missing sandbox does not
    spawn and is not a pass. For `contracts.verify-generated`, the only extra
    mounts are the private workspace tmpfs, the read-only stripped Git
    baseline, and the private offline cache copy. Host `.git`, host `HOME`,
    the host npm cache, and the host network stay unmounted. A missing cache
    is `dependency_cache_unavailable`. A missing baseline is
    `baseline_unavailable`. Neither code spawns the script, opens the
    network, nor mounts the host Git directory, and neither is a pass.
    Legacy histories are not retrofitted with this boundary.

## Executable test cases

T001 names these cases. Later tasks add the code. Each case must fail when
the invariant it protects is removed. Names are the required coverage, not a
claim that the tests already exist.

| Id | Case | Protects | Implementing task |
| --- | --- | --- | --- |
| VC-01 | Decode a valid `task-verification-contract/1` and reject extra keys, including any embedded profile id, empty check lists, duplicate pairs, shell characters, and argv fields. | Contract shape | T002 |
| VC-02 | Two canonical encodings of the same parameters produce the same `contractDigest`; key-order noise does not. | Digest stability | T002 |
| VC-03 | Catalog decode accepts the check table and the admission profiles above, including `orchestrator.typecheck`, `orchestrator.unit-test`, and `cargo.check` as direct argv. It rejects `npm run`, the historical strings `npm --prefix agent-orchestration run typecheck` and `npm --prefix agent-orchestration run test:unit`, a script-name parameter, an unknown executable token, and a profile that names an unknown check. | No untrusted runner | T002 |
| VC-04 | `cargo.test` parameters outside the package allowlist or the identifier grammar fail closed. Allowlisted declarations resolve to today's `cargo test` argv plus the catalog-constant discovery-runner `--config`. The task cannot add flags. Legacy replay keeps today's argv without that `--config`. | Bounded Cargo, backward compatible argv | T002 |
| VC-05 | `web.vitest` and `web.playwright` resolve only for enum `project` and `suite`, under Node `24.18.0`, with catalog-constant test roots, the trusted config closure, and no npm argv. `web.playwright` does not carry `webServer`. | Web and browser without shell | T002 |
| VC-06 | A contract that names a check absent from the catalog is `check_unknown`. | Catalog authority | T002, T003 |
| VC-07 | All-task preflight, with a later task assigned `web-frontend` and a schema-valid contract that lists only `git.diff-check`, returns `check_omitted` for `web.typecheck` and for `web.vitest` `{ "project": "web", "suite": "unit" }`. That task is not the next eligible task. No executor starts, and diff families are not consulted. | Admission comparison | T003 |
| VC-08 | Preflight codes `contract_missing`, `check_omitted`, `parameters_invalid`, `obligation_unassigned`, `toolchain_unavailable`, `sandbox_unavailable`, and `dependency_cache_unavailable` are distinct. The toolchain, sandbox, and cache cases do not start a model. `check_omitted` does not call `admitCorrection`. | Actionable admission | T003 |
| VC-09 | Worktree edits to the catalog or the obligation assignment after campaign bind do not change resolution. Either digest mismatch fails closed. | Frozen catalog and assignment | T003, T004 |
| VC-10 | A gate log that is tampered, rebound to another snapshot, or stripped of `contractDigest`, `catalogDigest`, or `assignmentDigest` fails verification. | Evidence binding | T004 |
| VC-11 | A discovery-required Cargo, Vitest, Playwright, or `node --test` gate with no authenticated `verification-discovery-proof/1` record, or with `selectedCaseCount === 0`, is `failed_domain` (`discovery_unproven`). A matching summary on stdout does not supply the count. `git.diff-check` does not open the discovery socket. | Discovery proof | T004 |
| VC-12 | A candidate diff that touches a runner-authority path does not spawn that runner (`runner_authority_mutated`). A diff that only touches test files still runs inside the sandbox. | Runner versus snapshot | T004 |
| VC-13 | Executor-reported commands that name a web suite do not add a gate and do not flip a zero-test result to passed. | Self-report is not authority | T004 |
| VC-14 | A legacy replay fixture resolves the same gates as before the patch, including the npm orchestrator typecheck identity, and does not gain a web check, `orchestrator.unit-test`, a direct-argv rewrite, a `bwrap` wrapper, a discovery socket, or the contracts workspace. | Frozen campaign compatibility | T004, T006 |
| VC-15 | After admission coverage has passed, an additive `web.playwright` request on the frozen catalog amends the contract, refuses continuation import of the previous pass, and requires a new run. The request does not change `profileIds` or `assignmentDigest`. | In-run amendment | T005 |
| VC-16 | Requests that remove a mandated check, substitute a weaker suite, change the profile, pass argv, use an executor origin before admission, or name an unknown id pause with the amendment reason codes and execute nothing. | No silent loosening | T005 |
| VC-17 | A second identical finding fingerprint with the same tree revision and the same validation digest stops with `unchanged_review_loop`, does not increment a model correction, and leaves the continuation snapshot restorable. | Loop bound | T006 |
| VC-18 | The same fingerprint after a new tree revision, or a changed fingerprint on the same tree, still admits a correction under the existing budget. A budget stop remains `correction_limit_exceeded`. | Progress is not a loop | T006 |
| VC-19 | End-to-end on a new campaign: a Rust task covers `rust-backend`, and a later T003-like task is assigned `web-frontend` with a contract that lists only `git.diff-check`. Preflight returns `check_omitted` and starts no executor. An operator amendment that adds the omitted `web.typecheck` and `web.vitest` unit checks, with equal parameters and the same assignment digest, clears a repeated preflight. A profile-weakening request pauses admission and still starts nothing. Independent validation then records nonzero discovery. A repeated unchanged review pauses with the loop diagnosis. Orchestrator unit, integration, and Temporal replay gates pass. The feature 006 snapshot is not mutated. | Spec scenario | T007 |
| VC-20 | Replay of histories without `verification-contracts-v1` never emits or requires `unchanged_review_loop`, `check_omitted`, catalog digests, or assignment digests. | Replay compatibility | T006, T007 |
| VC-21 | A `web-frontend` row that includes `boundChecks` is `assignment_binding_forbidden` and starts no executor. A clean `web-frontend` row whose contract omits `web.vitest` is `check_omitted`. An operator amendment that adds that omitted check with equal parameters, and does not add `boundChecks`, then passes a repeated preflight. | Closed profile cannot be weakened | T003, T005 |
| VC-22 | A candidate edit to `web/vite.config.ts`, to `web/vite-playwright-origin.ts`, to `web/hashed-static-shell-service-worker.ts`, or to `web/src/app/register_service_worker.ts` is `runner_authority_mutated` and does not spawn Vitest. A candidate edit to `web/playwright.config.ts`, including a changed `webServer.command`, does not spawn Playwright. On a byte-identical trusted tree, catalog decode accepts the indexed `npm run dev` only as `ignoredProductSpawn`. The Playwright server child is the catalog Vite argv via `execFile`, and the observed argv does not contain `npm`, `npm run dev`, or a shell. Decode fails with `runner_spawn_untrusted` when that string would be executed or when the materialized config still has `webServer`. | Config and spawn stay trusted | T002, T004 |
| VC-23 | With a worker-only secret file outside the snapshot, a planted worker environment value, and a host socket that are not in the sandbox mounts, a candidate test cannot read the secret, cannot read the planted value, cannot write the host path, and cannot connect to the socket. The host file is unchanged. If the probe observes the secret or the write succeeds, the case fails. When `bwrap` is absent the gate does not spawn and is not `passed`. | Candidate code stays sandboxed | T004 |
| VC-24 | A candidate diff under `agent-orchestration/` selects both `orchestrator.typecheck` and `orchestrator.unit-test`. Their argv is the direct `tsc` and `node --test` sequence, not `npm --prefix agent-orchestration run typecheck` or `npm --prefix agent-orchestration run test:unit`. The `node` argv starts with `-r` and the trusted discovery-seal module. The unit-test pattern does not select `integration/` or `replay/`. `node --test` uses `--test-isolation=process`, and its discovery count comes from the runner-parent record written by the sandbox entry pid. A profile `orchestrator` contract that omits `orchestrator.unit-test` is `check_omitted` and starts no executor. An edit to `agent-orchestration/package.json` scripts or to `agent-orchestration/tsconfig.test.json` is `runner_authority_mutated`. | Orchestrator family identity | T002, T003, T004 |
| VC-25 | A candidate test prints a Cargo, Vitest, or Playwright summary that claims one or more selected cases, while the runner parent selects zero tests or writes no discovery record. The gate is `discovery_unproven`, the printed line is not `selectedCaseCount`, and the attempt is not `passed`. When the same runner parent records a real selected case, the stored count is that record, not the printed line. | Forged stdout is not discovery | T004 |
| VC-26 | `contracts.verify-generated` runs under `bwrap` with `--unshare-net`, a private writable copy of the snapshot, a read-only Git baseline that has no remotes or host config, and an offline npm cache seeded from the two trusted lockfiles. The host worktree, host `.git`, host `HOME`, and host npm cache are not mounted. The pinned script exits 0 when regeneration matches that baseline, including both Git comparisons and the second-generation hash compare. Removing the cache or the baseline fails closed with `dependency_cache_unavailable` or `baseline_unavailable`, does not open the network, and does not mount the host Git directory. Generated-file drift still fails the Git comparison inside the workspace. | Contracts gate inside the sandbox | T004 |
| VC-27 | A fixture with one real selected test is run for `orchestrator.unit-test`, `web.vitest`, `web.playwright`, and `cargo.test`. The discovery socket is `AF_UNIX` `SOCK_SEQPACKET`, and the supervisor has `SO_PASSCRED` set before the receive. For the first three, the sandbox command is the one child of the `bwrap --json-status-fd` `child-pid`, not that init pid. The supervisor latches it only while `/proc/<pid>/exe` is the trusted adapter, accepts one connection whose `SO_PEERCRED` names that pid, and only then writes the ack byte. The adapter `execve`s the trusted runner with fd 253 kept open and `FD_CLOEXEC` clear across that exec only. The seal sets `FD_CLOEXEC` before any worker. The runner parent's `sendmsg` carries `SCM_CREDENTIALS` for that same latched pid, `selectedCaseCount` is the reporter's in-memory count, at least 1, and that one record is accepted. The adversarial half clears `FD_CLOEXEC` and lets a worker inherit the already-connected fd 253. The worker `sendmsg`s a record with a positive count. `SO_PEERCRED` on the supervisor socket still names the latched writer. `SCM_CREDENTIALS` on that `recvmsg` names the worker. The message is rejected, the gate is `discovery_unproven`, and the worker integer is not `selectedCaseCount`. The case fails if the implementation accepts the message because `SO_PEERCRED` matches. A worker `sendmsg` that puts the latched pid in its own `SCM_CREDENTIALS` fails with `EPERM` and is not a record. For `cargo.test`, the entry does not exec Cargo, Cargo's fd table is only stdin, stdout, and stderr, and the accepted count is the one authorized adapter message whose `SCM_CREDENTIALS` pid is that adapter, whose exe inode is still the adapter, and which matches the entry's harness parse. A descendant that inherited the adapter's connected socket is a different sending pid and does not add to the count. | Real selected test yields an accepted record; an inherited connection does not | T004 |
| VC-28 | A package with zero `#[test]` functions has a `build.rs` that writes a positive integer on every descriptor it can see, connects to the count socket and to `/run/lewo-discovery`, `sendmsg`s a positive count on any socket it can obtain, execs the target-runner adapter on a binary it wrote, and prints a Cargo summary claiming one selected test. Cargo was spawned with only stdin, stdout, and stderr, without a count pipe and without fd 253. No sender is authorized. Separately, a descendant that already holds the adapter's connected count socket `sendmsg`s a positive count: `SCM_CREDENTIALS` names that descendant, `SO_PEERCRED` still names the adapter, and the message is not a count. The gate is `discovery_unproven`. The forged integer is not `selectedCaseCount`. The same writes beside one real test still do not increase the stored count: an unauthorized message writes no record, and a clean one-test package without that `build.rs` records 1. | Build script cannot forge a Cargo count | T004 |

The feature 006 paused snapshot is not a fixture to mutate. VC-14 and VC-20
use recorded histories and synthetic legacy definitions. T008 is the only
task that may describe how an operator preserves that snapshot and rebinds a
new campaign around it.

## Non-goals

- Implementing decoders, preflight, evidence, amendments, or loop detection
  in this task.
- Resuming, rebasing, or rewriting the feature 006 campaign or its T003
  continuation snapshot.
- Changing `maxCorrectionAttempts` or publishing a new orchestration policy
  version.
- Treating `modern-web-guidance` as a trusted command.
- Opening production deploy, push, VPS, or Firebase gates.
