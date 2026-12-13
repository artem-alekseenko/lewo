# Spec Kit operations

Use Linux, Bash, Git, Python 3.11+ for the launcher and the exact uv version
in pyproject.toml. Run from the owning checkout. Use one writer and an
isolated clone for installation. After sync, verify the checked-in installation
before making changes. Stop on unexpected drift.

## Commands

```bash
./tooling/speckit/runtime sync
./scripts/speckit status
./scripts/speckit check-updates
./scripts/speckit install --dry-run
./scripts/speckit install
./scripts/speckit verify
```

Only sync provisions the local .venv from uv.lock. It builds the pinned Git
source using locked build dependencies. The Git wheel itself has no separate
LEWO digest. Diagnostics use isolated Python without bytecode writes.
All five operations emit JSON. Add --json for compact output. A nonzero exit
means stop and review the error. Status and verify run the same full read-only
checks of the pin, runtime, installed preset, native manifests, skill bytes,
template layers and Bash resolution. Status also shows installation metadata.
Only check-updates queries the official release API and resolves the Git tag.
It leaves the pin alone and fails on a moved current tag.

Spec Kit v1.5.0 always assigns a default for a nonempty installation.
It falls back to the first installed ID. The explicit `default = "grok"`
keeps `integration.json`, `init-options.json` and shared Bash and core
template command references deterministic. Shared hints use `/speckit-…`.
Each integration renders its own skills with its native invocation syntax.
The default neither restricts other integrations nor selects an application,
model or Temporal provider. See [launchers](README.md#launch-an-interactive-agent).

### Change integrations or refresh the preset

1. Start with a verified, Git-reviewed installation. Edit only
   `[tool.lewo-speckit.integrations]` in [pyproject.toml](pyproject.toml)
   to add or remove an ID in `enabled` or select an enabled `default`.
   Use `./tooling/speckit/runtime cli integration list` to look up IDs.
   The pin must provide a built-in multi-install-safe skills integration
   with its own project skills directory. Duplicate IDs and collisions fail.
   For a preset change edit the canonical files in `lewo-preset/` instead.
2. Run `./scripts/speckit install --dry-run`. Review the default, additions,
   changes and removals. Stop on drift or an unowned destination.
3. Run `./scripts/speckit install`, then `./scripts/speckit verify`.
   Repeat install and expect empty changes and removals. Review the Git diff.
   These operations never install or update the agent applications.
   See [launchers](README.md#launch-an-interactive-agent) for local checks.

The locked CLI stages the preset and native Bash integrations, runs
`integration use` for each to register the preset and refresh hashes, then
selects the default. A removal runs native uninstall on verified copies.
Only files confirmed by both uninstall and the old manifests can be deleted.
Unrelated skills, settings and feature selection stay in place. Keep upstream
upgrades separate from removals. Replacement is per file. Discard a partial
candidate after failure. Never edit generated files or hashes.

### What to review in Git

Review the pin, lock, preset and launcher together with each configured
agent's generated `speckit-*/SKILL.md` files. Under .specify review .gitignore,
init-options.json, integration.json, shared and per-agent manifests,
scripts/bash, templates, presets/.registry and presets/lewo. Keep executable
bits. Comparison ignores only a parsed UTC
installed_at value there. File hashes and rendered bytes remain checked.
Keep .venv, caches, local feature.json, extension overrides, adapter packages,
machine provenance and trust settings local. The native .specify/.gitignore
keeps feature.json local. Leave it absent for explicit selection.

## Future upgrades

1. Run `./scripts/speckit check-updates`. Record the stable tag and its full revision. Compare
   upstream core_pack commands, templates, integration rendering and Bash
   interfaces between the two Git revisions. Review any changed private
   rendering helpers used by the verifier.
2. In a clean isolated clone of the accepted revision, edit release-tag and
   the official Git rev in tooling/speckit/pyproject.toml. Update the
   preset.yml compatibility range for evaluation. Review dependency changes
   from `uv lock --project tooling/speckit`. Keep the accepted pin unchanged
   outside the clone.
3. Run sync, dry-run, install and verify above. Repeat install and expect an
   empty changes list. Follow the [selection example](README.md) on synthetic
   files. With Node from agent-orchestration/.nvmrc, locked npm dependencies
   and current compiled gate tests, run the following from the candidate root.

```bash
SK_RENDERED_ROOT="$PWD" timeout 150 tooling/speckit/.venv/bin/python -B -m unittest discover -s tooling/speckit
timeout 60 node --test agent-orchestration/dist-test/test/compatibility{,-cli}.test.js
git status --short --untracked-files=all
git diff --check
git diff
```

4. Review additions too, including ignored paths and permissions. Reject by
   discarding the isolated candidate. Acceptance is an explicit human review
   and tooling-only Git commit of the coherent inputs and outputs. Never
   include feature plans, baselines, policy or orchestration changes.

## Rollback

Use a fresh clone of the current product revision. Inspect the accepted
tooling-only commit and subsequent changes. For a single upgrade, reverse
only that commit with `git revert --no-commit "$upgrade_commit"`. Resolve
tooling conflicts by reviewing the last known good version. For several
upgrades, revert only the relevant tooling commits newest first. Keep product
history intact. Run runtime sync from the restored revision, verify, repeat
the focused tests and review `git diff --cached` before committing the
rollback. Never reuse another checkout's virtual environment. For the first
activation, preserve the old bootstrap instructions and use the corresponding
old checks if reverting all the way to legacy.
