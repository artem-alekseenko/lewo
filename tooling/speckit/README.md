# LEWO Spec Kit

The [lifecycle guide](LIFECYCLE.md) covers provisioning, upgrades and rollback.
The local preset supplies Specify, Clarify, Plan, Tasks, Analyze and Implement
plus spec, plan and tasks templates. The native package also ships stock skills
including Converge. Converge is outside LEWO authoring and must stay unused.
No Git or GitHub extension, issue publication or automatic handoff is enabled.

## New features

Give each feature a unique independent `specs/<feature>/` directory matching
the feature branch used by development-go.sh. Build its graph in tasks.md
from only its own tasks and dependencies. Establish prior behavior from
`docs/specification/`, `docs/adr/`, `contracts/` and tests at the selected
source revision, not from earlier feature directories. A feature that changes a
rule of `docs/specification/` has a task that updates it. Leave historical plans,
tasks and completion baselines unchanged. Correct mutable artifacts within
authoring authority before acceptance. Never extend a frozen plan. Put
subsequent work in a new independent follow-up plan.

During authorized feature setup create `specs/<feature>/development-baseline.json`
beside tasks.md, exclusively if absent, with this single JSON object:

```json
{
  "schemaVersion": "development-completion-baseline/1",
  "completedSourceTaskIds": []
}
```

Never overwrite an existing baseline automatically. Resolve discrepancies
before handoff. Start with unchecked rows. Include both files in the reviewed
feature revision. The launcher skips adoption of an empty baseline, but
agent-orchestration/src/workspace/completion-tracking.ts needs the file for
feature tracking. Only trusted tracking projects completion during execution.

Tasks checks final bytes with the [standalone gate](compatibility.md).
Analyze verifies them again alongside read-only semantic review. Neither
binds nor starts a campaign. The executor service resolves the selected
frozen definition and passes buildExecutorInstruction output to the provider.
It does not depend on invoking a Spec Kit skill. Implement respects that
assignment and stops for separate validation, review and acceptance.
Only separately authorized CommitTask may commit campaign work.

## Local authoring after installation

Start from the physical repository root with the locked environment provisioned.
Clear stale shell overrides and keep the feature selection process-local.

```bash
unset SPECIFY_INIT_DIR SPECIFY_FEATURE SPECIFY_FEATURE_DIRECTORY
export SPECIFY_FEATURE_NO_PERSIST=1
rt=./tooling/speckit/runtime
scripts=.specify/scripts/bash
"$rt" with "$scripts/create-new-feature.sh" --json --dry-run 'Example feature'
```

The creator allocates under specs, independent of Git. Check branches separately.
An occupied numeric preference such as `--number 9` advances past existing
spec directories. For an authorized new feature, omit --dry-run once and
use the returned SPEC_FILE parent. For an existing feature, select its
directory directly. Replace the example with the intended path.

```bash
export SPECIFY_FEATURE_DIRECTORY=specs/016-example-feature
"$rt" with "$scripts/check-prerequisites.sh" --json --paths-only
"$rt" with "$scripts/resolve-template.sh" plan-template --json
```

Confirm FEATURE_DIR and the files. Paths-only does not establish existence.
Keep both exports set for each authoring session. To switch, change only
SPECIFY_FEATURE_DIRECTORY and recheck the paths. The native .specify/feature.json
is an ignored local fallback. Without an explicit directory it can select an
old feature even with persistence disabled. Stop on missing or conflicting
selection. A branch or SPECIFY_FEATURE alone cannot select a plan.

### Launch an interactive agent

All four integrations are equally supported. From the same shell, launch
whichever application you use. Switching tools requires no configuration
change, `integration use` or reinstall. Spec Kit installation and verification
do not require the applications or check their versions. Before launching,
append `--version` if needed to confirm which application the name resolves to.

| Tool | Launcher | Project skills | Example invocation |
| --- | --- | --- | --- |
| Claude Code | `"$rt" with claude` | `.claude/skills` | `/speckit-plan` |
| Codex | `"$rt" with codex` | `.agents/skills` | `$speckit-plan` |
| Cursor | `"$rt" with cursor-agent` | `.cursor/skills` | `/speckit-plan` |
| Grok Build | `"$rt" with grok` | `.grok/skills` | `/speckit-plan` |

Each skill lives under `speckit-<name>/SKILL.md`. Use the invocation syntax
above for shared references such as `speckit.plan` or `/speckit-plan`.
For Grok discovery diagnostics, `"$rt" with grok inspect --json` reports
`projectTrusted` and skill sources. Untrusted checkouts can hide project skills.

The wrapper passes SPECKIT_PYTHON_EXECUTABLE to children. If a shell filters
it, run each Bash script through `"$rt" with` again. Check the pin with
`"$rt" cli version --json`. Tasks and Analyze use the standalone
[Compatibility Gate](compatibility.md). Neither a skill nor the Spec Kit
default selects a Temporal provider or changes the executor model.

Only for authorized setup on a mutable feature with a valid spec, run
`"$rt" with "$scripts/setup-plan.sh" --json`. This can create plan.md.
`"$rt" with "$scripts/setup-tasks.sh" --json` returns template content.
After authoring, run
`"$rt" with "$scripts/check-prerequisites.sh" --json --require-spec --require-tasks --include-tasks`
and the standalone gate. These commands never establish execution authority.
