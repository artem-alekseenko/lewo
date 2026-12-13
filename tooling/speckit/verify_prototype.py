"""Install and inspect the partial preset in a newly created disposable clone."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from foundation import (
    ROOT, SKILLS, compare_skill, compare_template, configured_release, inspect_manifest,
    preset_manifest, read_toml, sha256, verify_cli_version,
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def integration_snapshot(checkout):
    return {
        name: inspect_manifest(checkout, checkout / ".specify/integrations" / f"{name}.manifest.json")
        for name in (*SKILLS, "speckit")
    }


def refresh_legacy(reviewed, source, legacy, agents, sk):
    for name, expected in reviewed["manifests"].items():
        state = legacy[name]
        require(state["version"] == reviewed["legacy_version"] and state["recorded"] == expected,
                f"Unreviewed legacy manifest inventory or hashes for {name}")
        actual = {
            path: reviewed["customized"].get(path, digest)
            for path, digest in expected.items()
        }
        mismatches = sorted(path for path, digest in actual.items() if state["actual"][path] != digest)
        require(not mismatches, f"Unreviewed legacy managed bytes for {name}: {', '.join(mismatches)}")

    for name, expected in reviewed["preset"].items():
        path = source / name
        require(path.is_file() and sha256(path) == expected, f"Missing or altered reviewed preset input: {name}")

    for agent in agents:
        sk(f"refresh-core-{agent}", "integration", "upgrade", agent, "--force")


def reconcile_preset(checkout, source, manifest, default_agent, core, before, sk):
    for name, state in before.items():
        expected = core[name]
        skill = str(SKILLS[name]) if name in SKILLS else None
        drift = [skill] if name == default_agent else []
        require(state["drift"] == drift and state["version"] == expected["version"]
                and state["recorded"].keys() == expected["recorded"].keys(), f"Unexpected reconciliation state for {name}")
        unapproved = [
            path for path in state["recorded"]
            if path != skill and (
                state["recorded"][path] != expected["recorded"][path]
                or state["actual"][path] != expected["actual"][path]
            )
        ]
        require(not unapproved, f"Unexpected reconciliation changes for {name}: {', '.join(unapproved)}")
        if drift:
            require(state["recorded"][skill] == expected["recorded"][skill],
                    f"Unexpected recorded pre-preset task hash for {name}")
        if skill:
            compare_skill(source, checkout / skill, name, manifest)

    sk("reconcile-active", "integration", "upgrade", default_agent, "--force")


def verify(baseline, evidence):
    evidence.mkdir()
    checkout = evidence.resolve() / "checkout"
    origin = ROOT.parents[1]

    def run(label, *argv, cwd=origin, expected=0):
        argv = list(map(str, argv))
        result = subprocess.run(argv, cwd=cwd, capture_output=True)
        (evidence / f"{label}.stdout").write_bytes(result.stdout)
        (evidence / f"{label}.stderr").write_bytes(result.stderr)
        with (evidence / "commands.jsonl").open("a") as ledger:
            ledger.write(json.dumps({
                "label": label, "cwd": str(cwd), "argv": argv, "exit": result.returncode,
            }) + "\n")
        print(f"{label}: exit {result.returncode}", flush=True)
        require(result.returncode == expected,
                f"{label}: expected exit {expected}, see {evidence / (label + '.stderr')}")
        return result.stdout

    git_vars = run("git-environment", "git", "rev-parse", "--local-env-vars").decode().split()
    git_vars.extend(("GIT_NAMESPACE", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"))
    overrides = sorted(name for name in git_vars if name in os.environ)
    require(not overrides, f"Verification cannot use inherited Git overrides: {', '.join(overrides)}")
    reviewed = json.loads((ROOT / "legacy-review.json").read_text())
    require(baseline == reviewed["baseline"], "Use the exact SK-MIG-01 reviewed legacy baseline")
    run("clone", "git", "clone", "--no-local", "--no-hardlinks", "--no-checkout", origin, checkout)
    clone_root = run("clone-root", "git", "rev-parse", "--show-toplevel", cwd=checkout)
    require(Path(os.fsdecode(clone_root.rstrip(b"\n"))).resolve() == checkout,
            "Git must identify the new disposable checkout")
    run("checkout", "git", "switch", "--detach", baseline, cwd=checkout)
    require(run("head", "git", "rev-parse", "HEAD", cwd=checkout).decode().strip() == baseline,
            "Use the full SHA of the reviewed local baseline")
    require(not run("clean-input", "git", "status", "--porcelain", "--untracked-files=all", cwd=checkout),
            "Disposable clone did not start clean")
    tooling = checkout / "tooling/speckit"
    shutil.copytree(ROOT, tooling, dirs_exist_ok=True, ignore=shutil.ignore_patterns(".venv", "__pycache__"))
    spec = checkout / ".specify"
    pointer = spec / "feature.json"
    pointer_before = pointer.read_bytes()
    source = tooling / "lewo-preset"
    project = read_toml(tooling / "pyproject.toml")
    release = configured_release(project, read_toml(tooling / "uv.lock"))
    manifest = preset_manifest(source, release)
    preset_id = manifest["preset"]["id"]
    runtime = tooling / "runtime"
    original_state = json.loads((spec / "integration.json").read_text())
    default_agent = original_state["default_integration"]
    agents = [agent for agent in SKILLS if agent != default_agent] + [default_agent]
    missing_manifests = {"claude", "gemini", "cline"}
    require(default_agent == "cursor-agent"
            and set(original_state["installed_integrations"]) == set(SKILLS) | missing_manifests,
            "Unexpected baseline integration registry")

    def sk(label, *args, expected=0):
        return run(label, runtime, "cli", *args, cwd=checkout, expected=expected)

    def snapshot(label):
        data = integration_snapshot(checkout)
        (evidence / f"{label}.json").write_text(json.dumps(data, indent=2) + "\n")
        return data

    run("provision-noninteractive", "bash", "--noprofile", "--norc", runtime, "sync", cwd=checkout)
    verify_cli_version(release, json.loads(sk("version", "version", "--json")))
    legacy = snapshot("legacy-manifests")
    refresh_legacy(reviewed, source, legacy, agents, sk)
    core = snapshot("core-manifests")
    require(all(not entry["drift"] for entry in core.values()), "Core scaffold has manifest drift")

    sk("add-preset", "preset", "add", "--dev", source, "--priority", "5")
    added = snapshot("after-add")
    require({key: value["drift"] for key, value in added.items()} == {
        "codex": [], "cursor-agent": [str(SKILLS["cursor-agent"])], "speckit": [],
    }, "Preset add drift differs from the reviewed proof")
    for agent in agents:
        sk(f"use-{agent}", "integration", "use", agent)
        compare_skill(source, checkout / SKILLS[agent], agent, manifest)
    before = snapshot("before-reconciliation")
    reconcile_preset(checkout, source, manifest, default_agent, core, before, sk)
    for agent in agents:
        sk(f"use-after-reconcile-{agent}", "integration", "use", agent)
    after = snapshot("after-reconciliation")
    for name, entry in after.items():
        require(not entry["drift"] and entry["recorded"].keys() == core[name]["recorded"].keys()
                and entry["version"] == release.cli_version,
                f"Manifest drift, version or inventory change for {name}")
    for agent, path in SKILLS.items():
        require(str(path) in after[agent]["recorded"], f"Missing {agent} skill manifest entry")
        compare_skill(source, checkout / path, agent, manifest)
        shutil.copyfile(checkout / path, evidence / f"{agent}-effective.md")
    state = json.loads((spec / "integration.json").read_text())
    require(state["installed_integrations"] == original_state["installed_integrations"]
            and state["default_integration"] == default_agent, "Integration registry changed")
    status = json.loads(sk("status", "integration", "status", "--json", expected=1))
    require({(item["code"], item["integration"]) for item in status["findings"]} ==
            {("manifest-missing", agent) for agent in missing_manifests}, "Unexpected status problems")
    registry = json.loads((spec / "presets/.registry").read_text())["presets"][preset_id]
    require(registry["manifest_hash"] == "sha256:" + sha256(source / "preset.yml")
            and registry["registered_commands"] == {agent: ["speckit.tasks"] for agent in agents}
            and registry["registered_skills"] == {agent: ["speckit-tasks"] for agent in agents},
            "Preset registry does not match the canonical manifest or both contributions")
    for path in source.rglob("*"):
        if path.is_file():
            require(path.read_bytes() == (spec / "presets" / preset_id / path.relative_to(source)).read_bytes(),
                    f"Installed preset input differs: {path.name}")
    sk("resolve-preset", "preset", "resolve", "tasks-template")
    artifact = json.loads(sk("resolve-artifact", "artifact", "info", "template:tasks-template", "--json"))
    active = [layer for layer in artifact["stack"] if layer["active"]]
    require(len(active) == 1 and active[0]["presetId"] == preset_id
            and active[0]["strategy"] == "replace", "Expected the LEWO template to be the sole active layer")

    script = ".specify/scripts/bash/setup-tasks.sh"
    bare = evidence.resolve() / "bare-python"
    run("bare-venv", "uv", "venv", "--managed-python", "--python",
        project["project"]["requires-python"].removeprefix("=="), bare, cwd=checkout)
    with TemporaryDirectory(prefix=".sk-mig-feature-", dir=checkout) as directory:
        feature = Path(directory)
        (feature / "spec.md").write_text(
            "# Specification: Template fixture\n\n## User story\n\n"
            "As a contributor, I can resolve the tasks template for an explicitly selected feature.\n\n"
            "- FR-001: Return the LEWO tasks template when Bash runs in the disposable checkout.\n"
        )
        (feature / "plan.md").write_text(
            "# Plan: Template fixture\n\n## Technical context\n\n"
            "Run Bash setup with the locked Python runtime and compare the JSON template bytes.\n"
        )
        shutil.copytree(feature, evidence / "feature-fixture")
        feature_env = (
            "env", "-u", "SPECIFY_FEATURE", f"SPECIFY_FEATURE_DIRECTORY={feature}",
            "SPECIFY_FEATURE_NO_PERSIST=1",
        )
        template_command = (
            *feature_env, "env", "-u", "SPECKIT_PYTHON_EXECUTABLE", "-u", "SPECKIT_PYTHON",
            "-u", "VIRTUAL_ENV", "bash", "--noprofile", "--norc", runtime, "with", "bash", script, "--json",
        )
        template = json.loads(run("bash-template", *template_command, cwd=checkout))
        require(template["FEATURE_DIR"] == str(feature), "Bash did not resolve the synthetic feature")
        compare_template(checkout, source, template)
        inherited = run("bash-template-inherited", "env", "SPECIFY_FEATURE=unrelated",
                        f"SPECIFY_FEATURE_DIRECTORY={checkout / 'unrelated'}",
                        *template_command, cwd=checkout)
        require(json.loads(inherited) == template, "Inherited feature selection altered the synthetic fixture")
        payload = run("bash-without-pyyaml", *feature_env, "env",
                      f"PATH={bare / 'bin'}{os.pathsep}{os.environ['PATH']}",
                      f"SPECKIT_PYTHON_EXECUTABLE={bare / 'bin/python'}", "bash", script, "--json",
                      cwd=checkout, expected=1)
        require(not payload and "PyYAML" in (evidence / "bash-without-pyyaml.stderr").read_text(),
                "Bash must report missing PyYAML without emitting JSON")
    require(not feature.exists(), "Synthetic feature was not removed")
    require(pointer.read_bytes() == pointer_before, "Tracked feature pointer changed")
    (evidence / "feature-pointer.sha256").write_text(sha256(pointer) + "\n")
    run("runtime-without-pyyaml", bare / "bin/python", "-I", tooling / "foundation.py",
        "runtime-check", cwd=checkout, expected=1)
    require("requires PyYAML" in (evidence / "runtime-without-pyyaml.stderr").read_text(),
            "Runtime check must report missing PyYAML")
    with TemporaryDirectory(prefix=".sk-mig-runtime-", dir=checkout) as directory:
        absent_runtime = Path(directory) / "runtime"
        shutil.copyfile(runtime, absent_runtime)
        run("invalid-runtime", "bash", absent_runtime, "with", "false", cwd=checkout, expected=1)
    require("missing or invalid" in (evidence / "invalid-runtime.stderr").read_text(),
            "Wrapper must reject an absent interpreter before launching a child")
    run("protected-tracked", "git", "diff", "--exit-code", "HEAD", "--", "specs", "agent-orchestration",
        ".specify/feature.json", ".specify/memory/constitution.md", "AGENTS.md", ".agent", cwd=checkout)
    require(not run("protected-untracked", "git", "ls-files", "--others", "--exclude-standard", "--",
                    "specs", "agent-orchestration", cwd=checkout), "Unexpected new product or orchestration files")
    require(not (spec / "extensions").exists() and not (spec / "extensions.yml").exists(),
            "Unexpected extension state")
    print("Verified both effective skills, template bytes, manifest integrity and protected paths.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("baseline", help="Full commit SHA of the reviewed local baseline")
    parser.add_argument("evidence", type=Path, help="A new directory for the clone and check outputs")
    arguments = parser.parse_args()
    try:
        verify(arguments.baseline, arguments.evidence)
    except (OSError, ValueError, KeyError) as error:
        parser.exit(1, f"{error}\n")
