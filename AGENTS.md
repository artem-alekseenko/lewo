# Repository agent workflow

The owner works alone and wants an uninterrupted product flow. Spend effort on
the product, not on coordinating agents. Infrastructure problems get a short,
bounded fix or an escape hatch, never a multi-hour investigation loop.

## Spec Kit authoring

Choose any configured agent. Follow the [authoring guide](tooling/speckit/README.md)
with `SPECIFY_FEATURE_NO_PERSIST=1`
and `SPECIFY_FEATURE_DIRECTORY=specs/<intended-feature>`. Give each new feature
its own specification directory and independent task graph. Never use stock
`speckit.converge` for LEWO authoring. Never rewrite historical, accepted,
frozen or bound plans through authoring commands. Put additional work on a
frozen feature in a new follow-up feature. Every new plan must pass the
[Compatibility Gate](tooling/speckit/compatibility.md) on its final tasks.md
bytes. Structural compatibility grants no execution authority.

## Temporal-first task execution

When a user brings a feature, implementation plan, task list, or multi-step build
request, do not start implementing its product tasks yourself. First propose
execution through the local Temporal development orchestrator and explain the
feature/branch scope. Wait for the user's choice unless they already explicitly
requested Temporal. Direct implementation requires an explicit user preference.

Before handoff, you may inspect the repository, clarify requirements, prepare
SpecKit artifacts, validate task dependencies, and checkpoint existing work.

The rules of the orchestrator are in
[the development process specification](docs/specification/development-process.md),
its commands in [its README](agent-orchestration/README.md).

## Specification

Current product rules are in [docs/specification](docs/specification/README.md),
decisions in `docs/adr/` and API contracts in `contracts/`. A feature that
changes a rule updates it there in the same change. Until the owner approves
their deletion, older directories in `specs/` remain as history; do not take
present behaviour from them.

## Task size

Plans executed through Temporal consist of small tasks. Each task is one
concern (about 1–6 files, roughly ≤300 changed lines of non-test code), states
1–3 checkable acceptance criteria in its own text and declares its checks with
`(validation: …)`. Do not use `(scope: …)` declarations. Split design, backend,
frontend, tests and documentation into separate tasks; when in doubt, split.
Avoid open-ended goals ("harden", "detect any", "prevent all"). Before freezing
a plan, split any unfinished task that does not meet these rules. Stop handoff
if a frozen plan fails these checks.

## Starting and monitoring a campaign

Start a feature campaign with one command from the feature branch with a clean
tree:

```bash
npm --prefix agent-orchestration run -s development:go -- <feature-branch>
```

It sets `LEWO_COMMIT_TARGET_REF=refs/heads/<feature-branch>`, restarts a stale
runtime, runs preflight, adopts the feature's committed plan and baseline and
cancels the campaign if `executionBaseRevision` is not the feature tip. Never
infer completion from Markdown checkboxes or resume a different feature because
its task numbers overlap.

Monitor with `development:watch -- <workflowId>` running in the background and
report on its output (task accepted, campaign paused or completed). Do not poll
Temporal repeatedly with model reasoning. On a pause, watch saves unaccepted
work as a `wip/<feature>/<task>-…` branch; report the stop reason in two or
three sentences. Resume after a pause with a clear, already-fixed cause without
asking again. Non-blocking review findings are collected outside the repository
in `$LEWO_STORAGE_ROOT/followups/<feature>.md`.

## Models

Use the configured model profile (`development:models -- show`) and state it
when starting a campaign. Ask the owner only before the first campaign after a
profile change, when the owner asks for a change, or when a configured backend
is unavailable. Restarting the runtime after an orchestrator fix needs no new
question. Never change models inside a running campaign and never silently
substitute a model.

## Orchestrator problems and escape hatch

Record development orchestration incidents in `$LEWO_STORAGE_ROOT/incidents/`
(default `~/.local/share/lewo-agent-orchestration/incidents/`). Follow that
directory's README. Include the workflow and task, symptoms, verified cause,
each recovery attempt and its result, and the fix and verification if resolved.
Record measured time and token usage when available. Keep resolved incidents.

Small, direct fixes to the orchestrator (`agent-orchestration/`, `.agent/`) are
allowed when Temporal blocks product work for an infrastructure reason. Keep
them to small commits with focused tests, without SpecKit features, without
running them through Temporal and within about one hour of agent time. Stop the
runtime first; do not edit the root checkout while a commit is being applied.
Change the orchestrator only while no campaign runs or is paused: finish or
cancel the campaign first and adopt its accepted tasks in a new one. Therefore
never add `patched(` or another version branch to a Workflow.
`development:reset` clears local campaign data. Without `--apply` it only
prints the list; apply it only after the owner approves that list.

If a product task is blocked for infrastructure reasons for more than about an
hour, implement that product task directly with its local checks, then tell the
owner what was done and why. Do not start new infrastructure features (new
contracts, catalogs, loop detectors, security layers) without the owner asking.

## Boundaries

Preserve existing history. Do not push, publish or deploy without separate
authorization. Do not touch production (`lewo.app`, `lewo-prod`) or
`config-cherryserver`. Use the release procedures in `config-cherryserver`
with `-e lewo_release_approved=true` after explicit owner approval. A full
release runs `lewo-release.yml`.
Never throttle CPU, lower priority, set affinity or quotas, including in tests.

Use the verified `.github/workflows/lewo-production-release.yml` receiver on
`config-cherryserver` main. Check `production-candidate/readiness` before merging
a release PR. Run the full Rust, web and quickstart suites through manual **CI**
on the branch under test with all recovery inputs blank. Enable `load_tests` only if the
full workspace suite has not passed locally on the same product code. A release job on main
verifies and promotes a prebuilt candidate by digest. Use the documented
exact-main recovery procedure after a missing or stale candidate.
[Production release runbook](deploy/ansible/production-image-release.md)

## Release announcements

Every release to `lewo.app` that changes what users see or get adds an entry
at the top of [docs/announcements.md](docs/announcements.md) in plain Russian,
following the rules at the top of that file. Write it in the same PR as the
released features, before merging. Describe only what already works on
`lewo.app`. Ask the owner when it is unclear whether a change is visible.

## Commit messages

Use `type(scope): describe the change (Task-ID)` for every authored commit.
Use a Conventional Commits type, a kebab-case component and a concise imperative
description. Keep the header within 100 characters. Give each SpecKit feature
a unique specification number and combine it with the task number in commit
messages. Example `fix(service-worker): load assets on cache miss (LEWO-006-T028)`.
Use the existing tracker key for external tasks, for example `(PROJ-123)`.
Omit the suffix for work without a task.

Install the Git hook in a clone with `npm --prefix agent-orchestration ci`
followed by `npm --prefix agent-orchestration run hooks:install`. To check a
message directly, pipe it to `npm --prefix agent-orchestration run -s commitlint`.
See [the Git policy](.agent/policies/git.md#rv-git-006--commit-message-follows-repository-convention)
for Temporal and CI details.

This document applies to the coordinating interactive agent. A Temporal executor
already assigned one trusted frozen task must execute that task under `.agent/`
policies; it must not recursively offer or launch another campaign. The same
exception applies to the explicitly assigned reviewer role.

Read-only questions, diagnosis and reviews remain read-only unless the user also
requests changes. This policy does not authorize implementing fixes implicitly.
