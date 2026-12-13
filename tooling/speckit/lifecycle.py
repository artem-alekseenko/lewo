"""Read-only diagnostics and a single-writer, fresh-clone installation proof."""
import argparse
import datetime
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

if __name__ == "__main__":
    sys.path.insert(0, str(Path(__file__).resolve().parent))
import foundation as f

TOOLS = Path("tooling/speckit")
SOURCE = TOOLS / "lewo-preset"
SPEC = Path(".specify")
DEFAULT = "cursor-agent"
HISTORICAL = {"claude", "gemini", "cline"}
USE = [["integration", "use", name] for name in f.SKILLS]


def upgrade(name):
    return ["integration", "upgrade", name, "--force"]


INSTALL = [upgrade(name) for name in f.SKILLS] + [
    ["preset", "add", "--dev", str(SOURCE), "--priority", "5"], *USE]
REPAIR = [upgrade(DEFAULT), *USE]


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def read(path):
    return json.loads(path.read_bytes(), object_pairs_hook=f.unique_json_keys)


def config(root):
    tools = root / TOOLS
    project = f.read_toml(tools / "pyproject.toml")
    lock = f.read_toml(tools / "uv.lock")
    release = f.configured_release(project, lock)
    return project, lock, release


def git(root, *args):
    return subprocess.check_output(["git", "--no-replace-objects", "--no-optional-locks", *args], cwd=root,
                                   stderr=subprocess.PIPE, text=True, timeout=60).strip()


def identity(root):
    require(not any(k.startswith("GIT_") and k not in {"GIT_PAGER", "GIT_OPTIONAL_LOCKS", "GIT_TERMINAL_PROMPT"}
                    for k in os.environ), "Unset inherited Git overrides")
    require(root.resolve() == root and git(root, "rev-parse", "--show-toplevel") == str(root),
            "Unexpected physical checkout")
    return git(root, "rev-parse", "HEAD")


def discovery(root, release):
    try:
        tag = f.published_tag(release.repository, f.latest_stable(release.repository))
    except (ValueError, OSError):
        raise ValueError("Official release metadata unavailable or invalid") from None
    try:
        ref = "refs/tags/" + tag
        refs = git(root, "ls-remote", "--tags", release.repository, ref, ref + "^{}")
        revision = f.tag_commit(refs, tag)
    except (ValueError, OSError, subprocess.SubprocessError):
        raise ValueError("Git tag references unavailable or invalid") from None
    newer = f.is_newer(tag, release.tag)
    if tag == release.tag:
        decision = "matching" if revision == release.revision else "integrity-conflict"
    else:
        decision = "newer" if newer else "older"
    return dict(tag=tag, revision=revision, newer=newer, decision=decision)


def portable(path, data):
    # Preserve even whitespace and key order outside the single timestamp.
    if path == ".specify/presets/.registry" or path in {
        f".specify/integrations/{name}.manifest.json" for name in f.SKILLS
    }:
        pattern = rb'("installed_at": ")([0-9T:.+-]+)(")'
        matches = re.findall(pattern, data)
        require(len(matches) == 1, f"Unexpected timestamp in {path}")
        stamp = datetime.datetime.fromisoformat(matches[0][1].decode())
        require(stamp.utcoffset() == datetime.timedelta(0), "Expected UTC installation time")
        return re.sub(pattern, rb'\1UTC\3', data)
    return data


def inventory(root, paths):
    result = {}
    for relative in paths:
        base = root / relative
        require(base.resolve() == base and base.exists(), f"Missing or unsafe {relative}")
        for path in [base, *sorted(base.rglob("*"))]:
            name = str(path.relative_to(root))
            require(not path.is_symlink(), f"Unexpected symlink {name}")
            if path.is_dir():
                result[name] = "directory"
            else:
                require(path.is_file() and path.stat().st_nlink == 1, f"Unsupported file {name}")
                digest = hashlib.sha256(portable(name, path.read_bytes())).hexdigest()
                result[name] = ("x" if path.stat().st_mode & 0o111 else "-") + digest
    return result


def fingerprint(items):
    return hashlib.sha256(json.dumps(items, sort_keys=True).encode()).hexdigest()


CONFIG = [TOOLS / "pyproject.toml", TOOLS / "uv.lock"]
PROTECTED = ["specs", "agent-orchestration", ".agent", "AGENTS.md", ".specify/feature.json",
             ".specify/memory", ".github"]
OVERLAY = ["scripts/speckit", TOOLS / "lifecycle.py", TOOLS / "experiment.json", TOOLS / "expected.json"]


def candidate(root):
    return dict(source=fingerprint(inventory(root, [SOURCE])),
                configuration=fingerprint(inventory(root, CONFIG)))


def installation(root):
    files = inventory(root, [SPEC, ".agents", ".cursor"])
    registry = {key: files.pop(key) for key in (".specify/integration.json", ".specify/init-options.json")}
    managed = {key: value for key, value in files.items()
               if key != ".specify/feature.json" and not key.startswith(".specify/memory/")
               and key != ".specify/memory"}
    return dict(managed=fingerprint(managed), registry=fingerprint(registry))


def historical(root):
    return fingerprint(inventory(root, [SPEC, ".agents", ".cursor", SOURCE,
                                        TOOLS / "pyproject.toml", TOOLS / "uv.lock"]))


def receipt(root, name="experiment.json"):
    path = root / TOOLS / name
    require(path.resolve() == path, "Unsafe review input")
    return read(path)


def snapshot(root):
    expected = receipt(root, "expected.json")
    observed = installation(root)
    state = next((name for name, values in expected["installations"].items()
                  if values == observed), "unexpected")
    registry = read(root / SPEC / "integration.json")
    folder = root / SPEC / "integrations"
    missing = [name for name in registry["installed_integrations"]
               if name not in {p.name.removesuffix(".manifest.json") for p in folder.glob("*.manifest.json")}]
    drift = {}
    for name in [*f.SKILLS, "speckit"]:
        path = folder / (name + ".manifest.json")
        if path.exists():
            drift[name] = f.inspect_manifest(root, path)["drift"]
    return dict(state=state, **observed, version=registry["version"], default=registry["default_integration"],
                registered=registry["installed_integrations"], missing=missing,
                historical=sorted(HISTORICAL.intersection(missing)), drift=drift)


def probe(root):
    """Run only inside the pinned environment."""
    project, lock, release = config(root)
    f.validate_runtime(project, lock, release)
    import yaml
    result = dict(status="provisioned", version=release.cli_version, source=release.repository,
                  revision=release.revision, python=sys.version.split()[0], yaml=yaml.__version__,
                  preset_valid=False)
    try:
        manifest = f.preset_manifest(root / SOURCE, release)
    except ValueError:
        return result
    result.update(preset_valid=True, preset=manifest["preset"]["version"],
                  compatibility=manifest["requires"]["speckit_version"])
    state = snapshot(root)["state"]
    if state in ("installed", "authorized-drift") and candidate(root) == receipt(root, "expected.json")["candidate"]:
        for agent, path in f.SKILLS.items():
            f.compare_skill(root / SOURCE, root / path, agent, manifest)
        payload = subprocess.check_output(
            ["bash", ".specify/scripts/bash/resolve-template.sh", "tasks-template", "--json"],
            cwd=root, env=dict(os.environ, SPECKIT_PYTHON_EXECUTABLE=sys.executable))
        require(json.loads(payload)["TEMPLATE_CONTENT"].encode() ==
                (root / SOURCE / "templates/tasks-template.md").read_bytes(), "Effective template mismatch")
        result["effective"] = "both tasks skills and template"
    return result


def runtime(root):
    env = root / TOOLS / ".venv"
    python = env / "bin/python"
    require(env.resolve() == env, "Symlinked environment")
    if not python.is_file():
        return dict(status="not provisioned")
    require(python.parent.resolve() == python.parent and (env / "pyvenv.cfg").is_file(),
            "Unexpected virtual environment location")
    clean = {key: os.environ[key] for key in ("HOME", "PATH", "LANG") if key in os.environ}
    proc = subprocess.run([python, "-IB", root / TOOLS / "lifecycle.py"], cwd=root,
                          env=clean, capture_output=True)
    if proc.returncode:
        return dict(status="invalid runtime, preset or effective output")
    return json.loads(proc.stdout)


def status(root):
    head = identity(root)
    state = snapshot(root)
    inputs = candidate(root)
    reviewed = inputs == receipt(root, "expected.json")["candidate"]
    project, _, release = config(root)
    local = runtime(root)
    # Display simple declarations even without a YAML interpreter. Only probe validates them.
    source = (root / SOURCE / "preset.yml").read_text()
    def declaration(key):
        match = re.search(r'^  ' + key + r': "?([^"\n]+)"?$', source, re.M)
        return match[1] if match else None

    return dict(checkout=str(root), branch=git(root, "branch", "--show-current") or "detached",
                revision=head, candidate=vars(release), acceptance=project["tool"]["lewo-speckit"]["acceptance"],
                preset=declaration("version"), compatibility=declaration("speckit_version"),
                inputs=inputs, reviewed=reviewed, runtime=local, artifacts=state, effective=local.get("effective", "unverified"),
                representative=reviewed and state["state"] == "installed" and "effective" in local,
                complete=False, activation=False)


def plan(root, action, report):
    state = report["artifacts"]["state"]
    legacy = read(root / TOOLS / "legacy-review.json") if state == "legacy" else {}
    ops = []
    blocks = ["in-place activation unavailable"]
    if not report["reviewed"]:
        blocks.append("candidate inputs require review")
    elif state == "legacy" and action == "install":
        ops = INSTALL + REPAIR
    elif state == "authorized-drift" and action == "reconcile":
        ops = REPAIR
    elif state != "installed":
        blocks.append("no reviewed transition for this input")
    if not report["runtime"].get("preset_valid"):
        blocks.append("runtime verification required")
    return dict(action=action, blocked=blocks, cli=ops, affected=list(f.SKILLS),
                shared=[".specify/" + name for name in
                        ("templates", "scripts", "integrations", "integration.json", "init-options.json",
                         "presets", ".gitignore")],
                expected="refresh shared scaffold and skills, replace tasks, remove obsolete taskstoissues skills"
                         if ops else "no writes",
                at_risk=sorted(legacy.get("customized", {})) if ops else [],
                reconciliation=REPAIR if ops else [],
                scope="non-exhaustive, exact output checked only in fresh clone",
                requires=["reviewed origin and step fingerprints", "locked runtime sync and provenance",
                          "validated preset", "Cursor default before reconciliation", "single writer"])


def execute(root, argv, log):
    allowed = {"PATH", "HOME", "LANG", "UV_CACHE_DIR", "UV_PYTHON_INSTALL_DIR", "UV_OFFLINE"}
    env = {key: value for key, value in os.environ.items() if key in allowed}
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    proc = subprocess.run([root / TOOLS / "runtime", *argv], cwd=root, env=env, capture_output=True)
    log.append(dict(argv=["tooling/speckit/runtime", *argv], exit=proc.returncode))
    require(proc.returncode == 0, f"Runtime operation failed: {argv}")
    return proc.stdout


def destination(root, revision):
    require(identity(root) == revision, "Destination revision changed")
    require(not git(root, "status", "--porcelain", "--ignored", "--", *PROTECTED),
            "Protected path change")


def transition(root, revision, expected, commands, log, measure):
    """Execute a reviewed sequence with one more expectation than operations."""
    require(len(expected) == len(commands) + 1, "Incomplete transition evidence")
    for i, command in enumerate(commands):
        destination(root, revision)
        before = measure(root)
        require(before == expected[i], f"Unexpected input at step {i}")
        execute(root, ["cli", *command], log)
        destination(root, revision)
        after = measure(root)
        log[-1].update(before=before, after=after)
        require(after == expected[i+1], f"Unexpected output at step {i}")


def apply(root, review, action, log):
    report = status(root)
    require(report["reviewed"], "Unreviewed candidate")
    if report["representative"]:
        return report
    state = report["artifacts"]["state"]
    require(report["runtime"].get("preset_valid"), "Invalid runtime or preset")
    operations = plan(root, action, report)["cli"]
    if action == "install":
        require(state == "legacy", "Unreviewed installation input")
        transition(root, review["origin"], review["states"][:len(INSTALL)+1],
                   operations[:len(INSTALL)], log, historical)
        return apply(root, review, "reconcile", log)
    require(state == "authorized-drift" and report["runtime"].get("effective"),
            "Unreviewed reconciliation input")
    transition(root, review["origin"], review["states"][len(INSTALL):], operations, log, historical)
    result = status(root)
    require(result["representative"], "Final verification failed")
    return result


def prepare(owner, result):
    caller = identity(owner)
    review = receipt(owner)
    expected = receipt(owner, "expected.json")
    baseline = review["origin"]
    require(f.COMMIT.fullmatch(baseline) and f.sha256(owner / TOOLS / "experiment.json")
            == expected["historical_receipt"], "Unexpected historical receipt")
    git(owner, "merge-base", "--is-ancestor", baseline, caller)
    inputs = candidate(owner)
    require(inputs == expected["candidate"], "Unreviewed candidate inputs")
    tooling = inventory(owner, OVERLAY)
    root = Path(tempfile.mkdtemp(prefix="speckit-", dir="/tmp")) / "checkout"
    result.update(target=str(root), caller=caller, baseline=baseline, inputs=inputs,
                  tooling=fingerprint(tooling), operations=[], verified=False)
    git(owner, "clone", "--no-local", "--no-checkout", str(owner), str(root))
    require(identity(root) == caller and list(root.iterdir()) == [root / ".git"],
            "Unexpected clone destination")
    git(root, "merge-base", "--is-ancestor", baseline, caller)
    git(root, "switch", "--detach", baseline)
    destination(root, baseline)
    require(not git(root, "status", "--porcelain", "--ignored")
            and historical(root) == review["states"][0] and candidate(root) == inputs,
            "Unexpected clone input")
    for path in OVERLAY:
        require((root / path).resolve() == root / path, "Unsafe overlay destination")
        with (root / path).open("xb") as dest:
            dest.write((owner / path).read_bytes())
        shutil.copymode(owner / path, root / path)
    require(inventory(root, OVERLAY) == tooling and not os.path.lexists(root / TOOLS / ".venv"),
            "Unexpected tooling or runtime before provisioning")
    destination(root, baseline)
    return root, review


def experiment(owner, result):
    root, review = prepare(owner, result)
    log = result["operations"]
    execute(root, ["sync"], log)
    f.verify_cli_version(config(root)[2], json.loads(execute(root, ["cli", "version", "--json"], log)))
    report = apply(root, review, "install", log)
    count = len(log)
    before = inventory_bytes(root)
    for action in ("reconcile", "install"):
        require(apply(root, review, action, log) == report and len(log) == count
                and before == inventory_bytes(root), f"Repeat {action} changed state")
    destination(root, review["origin"])
    result.update(verified=True, repeat_forces=0, repeated=["reconcile", "install"], final=report)


def inventory_bytes(root):
    return {str(p.relative_to(root)): f.sha256(p) for folder in (SPEC, ".agents", ".cursor")
            for p in (root / folder).rglob("*") if p.is_file() and not p.is_symlink()}


def main(root):
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="action", required=True)
    for action in ("status", "verify", "check-updates", "install", "reconcile"):
        sub = subs.add_parser(action, allow_abbrev=False)
        sub.add_argument("--json", action="store_true", help="compact JSON")
        if action in ("install", "reconcile"):
            group = sub.add_mutually_exclusive_group(required=True)
            group.add_argument("--dry-run", action="store_true")
            group.add_argument("--experiment", action="store_true", help="run full proof in a new clone")
    args = parser.parse_args()
    result = {}
    code = 1
    try:
        identity(root)
        require(git(Path.cwd(), "rev-parse", "--show-toplevel") == str(root), "Cross-checkout invocation")
        if getattr(args, "experiment", False):
            experiment(root, result)
            code = 0
        else:
            result = status(root)
            state = result["artifacts"]["state"]
            if args.action == "check-updates":
                result["latest"] = discovery(root, config(root)[2])
                if result["latest"]["decision"] == "integrity-conflict":
                    raise ValueError("Release integrity conflict: configured tag resolves to a different revision")
                code = 0
            elif getattr(args, "dry_run", False):
                result["plan"] = plan(root, args.action, result)
                code = int(state == "unexpected" or not result["reviewed"])
            elif args.action == "verify":
                code = int(not result["representative"])
            else:
                code = 1 if (state == "unexpected" or not result["reviewed"]
                             or result["runtime"]["status"].startswith("invalid")) else 3
    except (OSError, ValueError, TypeError, KeyError, IndexError, AttributeError, StopIteration,
            subprocess.SubprocessError) as error:
        result["error"] = str(error) if isinstance(error, ValueError) else type(error).__name__
        print(result["error"], file=sys.stderr)
        if "target" in result:
            result["verified"] = False
            target = Path(result["target"])
            if (target / ".git").is_dir():
                try:
                    result["changes"] = git(target, "status", "--porcelain", "-uall").splitlines()
                except (OSError, subprocess.SubprocessError):
                    result["changes"] = "unavailable, inspect retained target"
    print(json.dumps(result, indent=None if args.json else 2))
    return code


if __name__ == "__main__":
    print(json.dumps(probe(f.ROOT.parents[1])))
