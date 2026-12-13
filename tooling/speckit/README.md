# LEWO Spec Kit preset foundation

**Proposed foundation. Verify in disposable clones. Primary checkout activation is deferred.**

The preset carries the reviewed tasks command and historical tasks template plus the accepted specify command and specification template and the proposed clarify command. The other LEWO customizations still live in the existing integration files and templates. A target CLI refresh would replace those live customizations with upstream output. Historical sample rows will be fixed in SK-MIG-06.

## SK-MIG-04 review

Use the shared manager from the migration root. See [the review profile
contract](LIFECYCLE.md#proposed-candidate-review) for exit codes, safety
boundaries, historical reproduction and the next contribution procedure.

```bash
./scripts/speckit status --profile proposed --json
./scripts/speckit install --dry-run --profile proposed --json
./scripts/speckit install --experiment --profile proposed --json
```

Keep preset version 0.1.0 during this unpublished migration. There is no
per-contribution bump rule and the version renders into both tasks skills.
Git and GitHub extensions remain deferred. The caller selects the checkout
and any desired branch separately. Specify accepts an explicit directory or
allocates one under specs independently of Git. Set SPECIFY_FEATURE_NO_PERSIST=1
for disposable work and pass the directory to later commands. The standalone
Bash creator allocates under specs and does not implement the explicit override.

The original tasks-only experiment and verify_prototype.py require the
accepted historical checkout. The history integration tests recover it with
a detached clone of c982c145692b4675a29764105d5add426f0981b7. Neither historical
receipt changes. SK_HISTORY_TESTS=1 also runs the expanded proof.

## Version and source ownership

- `pyproject.toml` records the official upstream Git repository, release policy, proposed release tag, exact commit, and Python and uv requirements. The expected CLI version is derived from the stable tag. `uv.lock` resolves that source and locks the CLI, runtime and build dependencies, including registry artifact hashes. Use `runtime sync` to consume the lock.
- `lewo-preset/preset.yml` owns the preset version and the compatibility declaration. The declaration covers the tested upstream release. During an upgrade, evaluate the candidate with a provisional declaration in its isolated checkout. Expand or replace the declaration based on compatibility evidence at acceptance.
- Discover explicitly using GitHub's latest published stable release endpoint. Capture the tag once, peel the Git tag to its commit, check the pinned source and CLI version, then verify the candidate integrations and runtime in isolation. Human acceptance promotes the reviewed configuration. Keep the prior accepted Git revision, source and lock together for rollback. The legacy global installation remains the current operational baseline.
- The preset owns LEWO customizations. `AGENTS.md`, the constitution and `.agent/policies/` remain the policy sources. Spec Kit owns managed integrations, installed preset copies and manifests. Regenerate those files with the CLI and verify their contents and hashes. Preserve committed product plans, task definitions, baselines and the Temporal parser and validation authority.
- Version portable outputs where revision-specific agent bootstrap needs them. Decide the exact output list in SK-MIG-02 and verify checkout-independent bytes. Provision the local uv environment, extension overrides, executable adapter packages and their provenance, user trust, and per-checkout feature selection locally. Registry install timestamps and absolute paths in diagnostic output can vary.

## Provision and verify

Run from the root of the migration clone with Bash, Git and the uv version in `pyproject.toml`. The first sync installs hashed dependency wheels and the locked build backend. The second builds the pinned Git source with that backend and checks the interpreter, PyYAML and CLI provenance. The Git-built wheel and uv binary have no separate LEWO artifact hash. uv provisions the specified CPython patch release using its managed distributions. Linux x86-64 is the verified platform.

```bash
./tooling/speckit/runtime sync
./tooling/speckit/runtime cli version --json
./tooling/speckit/.venv/bin/python tooling/speckit/test_foundation.py

scratch="$(mktemp -d)"
./tooling/speckit/.venv/bin/python -I tooling/speckit/foundation.py discover > "$scratch/discovered.json"
# Use the configured tag for an exact replay even after GitHub publishes a newer release.
tag="$(./tooling/speckit/.venv/bin/python -c 'import tomllib; print(tomllib.load(open("tooling/speckit/pyproject.toml", "rb"))["tool"]["lewo-speckit"]["release-tag"])')"
curl -fsSL "https://api.github.com/repos/github/spec-kit/releases/tags/$tag" -o "$scratch/configured-release.json"
./tooling/speckit/.venv/bin/python -I tooling/speckit/foundation.py release --metadata "$scratch/configured-release.json"
# Only in the SK-MIG-02 historical checkout for the next two commands.
baseline="$(./tooling/speckit/.venv/bin/python -c 'import json; print(json.load(open("tooling/speckit/legacy-review.json"))["baseline"])')"
./tooling/speckit/.venv/bin/python tooling/speckit/verify_prototype.py "$baseline" "$scratch/proof"
```

Supply the exact legacy commit recorded in `legacy-review.json` to `verify_prototype.py`. The fixture records the approved SK-UPGRADE-03 inventory and customized hashes for this one experiment. The harness verifies it and the preset source before forced refresh, checks both rendered skills before reconciliation, and resolves the Bash template using a synthetic feature. It records exact invocations and exits and verifies output bytes separately. Provisioning can use a warm uv cache offline. Explicit release discovery and Git tag verification use the official upstream network endpoints.

To give an agent the interpreter, run the launcher from its provisioned checkout or a subdirectory in that checkout. The wrapper checks checkout identity and rejects inherited Git repository-selection overrides. It preserves the caller's working directory and sets `SPECKIT_PYTHON_EXECUTABLE` for the launched process and its descendants.

```bash
./tooling/speckit/runtime with codex
./tooling/speckit/runtime with cursor-agent
# For an independent Cursor IDE instance, use a fresh local profile.
./tooling/speckit/runtime with cursor --user-data-dir "$(mktemp -d)" .
```

An already running IDE needs its own configured launch environment. SK-MIG-02 owns IDE and agent bootstrap, preflight, reconciliation, and the proposed repository-facing lifecycle commands.
