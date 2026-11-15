# Repository agent workflow

## Temporal-first task execution

When a user brings a feature, implementation plan, task list, or multi-step build
request, do not start implementing its product tasks yourself. First propose
execution through the local Temporal development orchestrator and explain the
feature/branch scope. Wait for the user's choice unless they already explicitly
requested Temporal. Direct implementation requires an explicit user preference.

Before handoff, you may inspect the repository, clarify requirements, prepare
SpecKit artifacts, validate task dependencies, and checkpoint existing work.
Do not silently fall back to manual implementation if Temporal is unavailable:
report the blocker and ask how to proceed. Changes to the orchestrator beyond
normal configuration require explicit authorization.

For an approved campaign, bind the exact committed plan, feature-specific target
branch and reviewed completion baseline. Never infer completion from Markdown
checkboxes or resume a different feature because its task numbers overlap.
For a feature campaign, explicitly set `LEWO_COMMIT_TARGET_REF` to the exact
`refs/heads/<feature-branch>` value for both runtime and adoption, then verify
that adoption reports the feature tip as `executionBaseRevision`. Cancel the
campaign immediately if that revision does not match; never let it fall back to
`main`.
Preserve existing history; do not push, publish or deploy without separate
authorization. Monitor execution and report verified outcomes, not just startup.

Before every new Temporal campaign or restart, show the user the expected
executor and reviewer backend, model and reasoning effort, and ask whether to
keep or change them. Wait for an explicit choice for that launch; authorization
to use Temporal alone is not model selection. Read the actual configured profile
and runtime status, rather than guessing. If the user chooses a change, stop the
runtime safely, update the role profile, restart and verify it before starting
the campaign. Do not change models in an already-running campaign implicitly;
its runtime identity and model profile are frozen. Report any failure to inspect
or change the profile instead of silently selecting a substitute.

This rule applies to the coordinating interactive agent. A Temporal executor
already assigned one trusted frozen task must execute that task under `.agent/`
policies; it must not recursively offer or launch another campaign. The same
exception applies to the explicitly assigned reviewer role.

Read-only questions, diagnosis and reviews remain read-only unless the user also
requests changes. This policy does not authorize implementing fixes implicitly.
