# Spec Kit management during migration

Use the executable from its physical Git checkout. Diagnostics need Linux, Git
and Python 3.11+ with tomllib. No activation command exists. A successful test,
commit or local acceptance edit cannot enable one. Only the owner can approve
a future rollout for a specific reviewed revision, lock and generated tree.
Future launchers must verify that revision against an independently trusted
owner approval and check local artifacts before use. This proof has no such grant.

## Proposed candidate review

The manager accepts `--profile proposed` on status, verify, install and
reconcile. Omitting it selects the historical expectations. The expanded
source fails that historical comparison with exit 1. No fallback occurs.
The selector names one repository-owned review input, never a file path,
revision or destination. Use trusted tooling and one writer.

```bash
./scripts/speckit status --profile proposed --json
./scripts/speckit verify --profile proposed --json
./scripts/speckit install --dry-run --profile proposed --json
./scripts/speckit reconcile --dry-run --profile proposed --json
./scripts/speckit install --experiment --profile proposed --json
./scripts/speckit reconcile --experiment --profile proposed --json
```

On the unchanged legacy installation the respective exits are 3, 1, 0, 0,
0 and 0. Status reports missing historical manifests. Verify requires an
installed representative. The install preview includes the repair sequence.
Reconcile alone has no legacy transition. Both experiments independently
start at the profile origin in new detached clones and exercise the entire
sequence, including a real repair. Neither accepts a destination. In the
retained target, verify with the same selector exits 0 and both previews
have empty operation lists. Diagnostics and previews work offline. Source
or profile mismatches fail before clone allocation. Unknown installations
fail closed. Ordinary writes remain unavailable.

The SHA-256 pin in lifecycle.py binds the exact independently derived
candidate.json bytes. The origin pins a clean base with the locked runtime
configuration and initial installation. The candidate object binds source
and configuration separately. The states array contains managed and registry
digests before the first CLI write and after each INSTALL and REPAIR step.
The stale map names each permitted default-integration path and its prior
recorded and effective hashes. The entire installation digest binds all
siblings and the other manifests. No count-based exception is used.

Only in the verified fresh clone does the manager overlay the preset,
profile, launcher and verification code. The existing transition executor
checks candidate and installation identities plus protected paths around
each write. Before repair the locked probe compares all explicit command
renderings, installed copies, preset provenance and template layers and
Bash content. The repair log includes the pre-force plan and checks.
Repeats may run read-only resolution but must leave the raw inventory and
write log unchanged. Historical receipts stay immutable. Replay the original
proof from a detached SK-MIG-02 checkout as in HistoricalIntegration.

The JSON fields profile and technical_review identify the selected evidence
and review state. The proposed profile keeps reviewed false, acceptance
proposed, complete false and activation false even when representative is
true. The pin detects mismatched evidence under trusted tooling. It grants
no operational authority. After review the owner can record technical
acceptance of the exact profile digest, candidate identities and reviewed
revision in the migration acceptance record. Preserve that receipt and
revision for replay. This decision requires no activation or change to the
runtime acceptance field.

For the next contribution, extend the explicit foundation inventory and any
render-specific checks. Use an isolated reference generation to compare all
intermediate inventories to the previous review, including stale identities,
effective content and unaffected files. Supply independently checked values
in candidate.json and update the review pin together. Re-run both experiments
and the full suite before requesting human review. The same clone, probe,
plan, transition and no-op logic applies. Retain the prior review by revision.
The synthetic template test exercises the additional resolution path.
Review unreadable-hook readiness consistently in later migrations.

## Historical interface

The following tasks-only examples and receipt descriptions apply to the
accepted SK-MIG-02 checkout without a selector.

| Command under ./scripts/speckit | Contract |
|---|---|
| status | Offline. Exit 3 for qualified findings including historical missing manifests, 1 for unexpected drift or invalid runtime. |
| check-updates | Explicit GitHub latest published stable lookup and Git tag resolution. No uv prerequisite. Exit 0 for matching, newer or older. Exit 1 for identity conflict or invalid or unavailable sources. |
| verify | Exit 0 only for the representative installed tasks proof. Legacy, missing runtime or drift exits 1. |
| install --dry-run | Show the applicable installation sequence and risks for this checkout. |
| reconcile --dry-run | Show repair only for the exact reviewed stale state. Legacy has no repair transition. |
| install --experiment or reconcile --experiment | Run the same end-to-end proof, including creation of the stale state, repair and repeat checks. Always create a fresh private clone. Retain it at target for review. |
| --help | Show usage. Missing modes, upgrades, rollback and destination arguments fail parsing with exit 2. |

Other successful commands exit 0. Failures exit 1. A preview returning 0
means a plan was produced, including blocked reasons. Output is JSON, compact
with --json. Errors may also appear on stderr. Parse errors use argparse stderr.

## JSON contract

* checkout, revision and branch identify the caller's tree. candidate contains
  repository, tag and revision. acceptance describes the proposal. preset and
  compatibility display the simple YAML declarations, unchecked until runtime.preset_valid.
* runtime.status distinguishes not provisioned, provisioned and invalid.
  Successful probes expose version, source, revision, python and yaml after
  checking installed distribution provenance against the project and lock.
* artifacts.version is the checkout scaffold version. The global CLI is never
  invoked. artifacts.state is legacy, authorized-drift, installed or unexpected.
  managed and registry are independent fingerprints checked against expected.json. registered, default, missing,
  historical and drift describe the registry and manifest discrepancies.
* effective names the checked subset or says unverified. representative requires
  installed content plus both rendered tasks skills and actual Bash template
  resolution. complete and activation are always false. Missing Claude, Gemini
  and Cline inventories remain visible even on a passing representative proof.
* inputs separates source from configuration. reviewed means those inputs match
  evaluation evidence. It grants no activation authority.
* latest adds tag, revision, newer and decision. Compare numerically. Only an
  equal tag with the same exact peeled commit is matching. An equal tag with
  another commit returns integrity-conflict and an error. An older result
  never requests a downgrade. No outcome changes the selection.
  plan adds action, cli argument arrays, reconciliation, requires, affected,
  shared, at_risk, expected, scope and blocked. Experiments return target,
  caller, tooling digest, baseline, inputs, operations with argv and exit,
  before and after hashes on successful transitions, verified, repeated,
  repeat_forces and final diagnostics.
  On failure inspect error and any retained target and changes. Never assume rollback.

## Evidence and safety

Use one writer. The caller may be the reviewed origin or any descendant
with the same candidate inputs. The caller revision and working manager digest
are recorded separately. The historical receipt is pinned by expected.json.
Git replacement objects are disabled. Both caller and fresh no-local clone
must prove ancestry. Before detached checkout the clone must have the caller
tip and no working files. Only after verifying the precise origin, clean
tree, initial digest and identical candidate does the manager copy its own
entry point, module and two receipts exclusively into absent files.
Thus a commit containing the manager creates no collision. No target can be
supplied or resumed. Use trusted tooling, Git configuration, Python and uv.
The manager checks Git selection and physical roots and rejects unexpected links
in managed trees. It does not isolate malicious code in a local interpreter.

experiment.json is a review fixture, never written by the manager. Its nine
SHA-256 values bind the input and each successive CLI output in install preview
order. They come from separate execution of the accepted prototype on the
reviewed legacy baseline. The first includes the reviewed legacy customizations.
For reproduction capture the three output directories before each of the
eight CLI writes and after the last, with the same source, project and lock,
and call lifecycle.artifacts on each tree. Review actual differences before
accepting new expectations. Never bless a failing checkout by copying its digest.

Each digest hashes sorted JSON of relative paths to directory markers or
executable markers and content hashes across .agents, .cursor, .specify,
the canonical preset, project and lock. Only the UTC installed_at value in
the two agent manifests and preset registry is masked. Shared manifest bytes
remain exact. This binds prior recorded hashes, actual bytes, inventory, registry
and default separately from upstream's self-report. The sixth state permits
only the observed stale Cursor tasks record. Both skills must match the canonical
command before repair, including generated metadata, script and argument
substitutions, and the two hook examples using dollar for Codex and slash for
Cursor. A failed write stops the sequence. Inspect the retained clone, then
rerun in a new one. Never edit manifest hashes.

## Independent checks and future contributions

Ordinary status compares the two registry and initialization documents
separately from generated contents in the three managed trees. Unknown files
there fail closed. Memory and feature selection remain subject to path safety
checks but their bytes do not decide installation integrity. Before and after
each experimental write Git checks protected paths including ignored and
untracked files. The historical digest also binds feature and memory bytes.
Source and project/lock fingerprints are separate from both installation
checks and the installed runtime provenance probe.

expected.json contains only aggregate review digests. For this migration its
legacy, authorized-drift and installed values are installation() on independently
captured prototype states 0, 5 and 8 after verifying all nine historical hashes.
The candidate values are candidate() on state 0. Neither diagnostic nor
execution commands rewrite these files.

For a new contribution, extend the explicit foundation contribution list,
validate canonical files and add a focused check of the effective output.
Capture independent reference outputs in fresh clones and review differences,
including prior manifest records, bytes, registry and protected paths.
Supply reviewed before/after values and a measurement function to transition.
Add negative fixtures and obtain human review before changing expectations.
Keep the historical receipt immutable. A new candidate needs separate reviewed
evidence. A changed candidate cannot run this historical proof. The synthetic
tests exercise a template and a separate reference tree without adding real
contributions or introducing a plugin API.

For a future accepted revision derive expected portable content from trusted
Git blobs at that revision using the same inventory comparison. Check local
metadata semantics against reviewed generation evidence. Retire historical
transition fixtures when the migration proof is retired. No permanent duplicate
file manifest is needed. Selecting a new version requires separate review.

## Proposed distribution after acceptance

| Class | Paths and handling |
|---|---|
| Canonical | Commit tooling/speckit/lewo-preset, project, lock, runtime and management code. |
| Portable outputs | Commit reviewed .agents/skills and .cursor/skills, .specify/scripts, templates, generated .gitignore and installed presets/lewo mirror so exact revision instructions and resolution work immediately. |
| Portable upstream metadata | Commit .specify/integration.json, init-options.json and integrations/speckit.manifest.json as generated. |
| Mixed metadata | Preserve generated Codex and Cursor manifests and presets/.registry intact from one reviewed build with the outputs. Their installed_at is build history. Fresh local generation can differ there alone. Never rewrite timestamps or hashes for Git. |
| Checkout-local | Provision adapter packages and packages.json only if later approved. Keep local overrides private. Leave tracked .specify/feature.json untouched until separately migrating it to ignored per-checkout selection. |
| User-local | Execution trust, credentials, IDE configuration and user caches stay outside Git. |
| Temporary | Keep clone paths, absolute interpreter and template diagnostics, logs and evidence outside source. |
| Runtime | Provision ignored tooling/speckit/.venv per checkout through runtime sync. Interpreter links and launcher shebangs are absolute. Never copy the environment. |

## Agent process checks

Only use harmless probes during migration. In each isolated checkout run

```bash
tooling/speckit/runtime with sh -c '"$SPECKIT_PYTHON_EXECUTABLE" -IB -c "import sys,yaml; print(sys.executable,yaml.__version__)"'
```

Expect this checkout's tooling/speckit/.venv/bin/python and locked PyYAML.
Missing environments fail before the child starts. Provision only in an
authorized checkout from its root. After rollout, launch Codex or Cursor CLI
with tooling/speckit/runtime with codex or tooling/speckit/runtime with cursor-agent.
The wrapper sets SPECKIT_PYTHON_EXECUTABLE for descendants, without replacing
the global CLI. Repeat the probe from the actual agent shell, first without
the wrapper to test inheritance. If a shim or service drops the variable,
wrap each Spec Kit subprocess directly using runtime with.

For an independently launched Cursor IDE or existing process, open the
checkout and run the probe separately from its integrated terminal and agent
shell. Compare the unwrapped and wrapped child paths. Use explicit per-command
wrapping even if another terminal has the export. For process inheritance
fully quit all instances before launching through runtime with cursor .
and repeat both checks. Do not change global settings. No IDE or agent service
is required for the automated tests.

Run permanent offline lifecycle tests with system Python. Run the complete
suite with the provisioned interpreter, historical legacy inputs and a warm
uv cache for offline integration. SK_HISTORY_TESTS explicitly requests a
fresh clone, locked provisioning and the full historical experiment.
SK_RUNTIME_TESTS enables real interpreter and synthetic manifest checks.
Neither test switch authorizes a supplied destination.

```bash
PYTHONPATH=tooling/speckit python3 -B -m unittest -v test_lifecycle.Lifecycle test_lifecycle.History
SK_RUNTIME_TESTS=1 SK_HISTORY_TESTS=1 tooling/speckit/.venv/bin/python -B -m unittest discover -v -s tooling/speckit
```
