"""Inspect a checkout or explicitly install validated native Spec Kit output."""
import argparse
from dataclasses import dataclass
import datetime
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

import foundation as f

TOOLS = Path("tooling/speckit")
SOURCE = TOOLS / "lewo-preset"
SPEC = Path(".specify")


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


@dataclass(frozen=True)
class Integrations:
    default: str
    skills: dict[str, Path]


def integrations(enabled, default):
    from specify_cli.integrations import get_integration
    from specify_cli.integrations.base import SkillsIntegration

    require(isinstance(enabled, list) and all(isinstance(k, str) for k in enabled)
            and len(enabled) == len(set(enabled)), "Expected unique integration identifiers")
    require(default in enabled, "Default integration must be enabled")
    skills = {}
    for key in enabled:
        agent = get_integration(key)
        require(isinstance(agent, SkillsIntegration) and agent.key == key
                and agent.multi_install_safe, f"Unsupported native multi-install skill integration {key}")
        path = agent.skills_dest(Path("."))
        require(re.fullmatch(r"\.[a-z0-9_-]+/skills", str(path))
                and path.parts[0] not in {".git", ".specify"} and path not in skills.values()
                and agent.registrar_config["dir"] == str(path), f"Unsafe or conflicting skill path {path}")
        skills[key] = path
    return Integrations(default, skills)


def configured(project):
    settings = project["tool"]["lewo-speckit"]["integrations"]
    return integrations(settings["enabled"], settings["default"])


def git(root, *args):
    return subprocess.check_output(["git", "--no-replace-objects", "--no-optional-locks", *args], cwd=root,
                                   stderr=subprocess.PIPE, text=True, timeout=60).rstrip("\n")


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
    if path == ".specify/presets/.registry" or re.fullmatch(
            r"\.specify/integrations/[a-z0-9-]+\.manifest\.json", path):
        pattern = rb'("installed_at": ")([0-9T:.+-]+)(")'
        matches = re.findall(pattern, data)
        require(len(matches) == 1, f"Unexpected timestamp in {path}")
        stamp = datetime.datetime.fromisoformat(matches[0][1].decode())
        require(stamp.utcoffset() == datetime.timedelta(0), "Expected UTC installation time")
        return re.sub(pattern, rb'\1UTC\3', data)
    return data


def effective(root, manifest, source, targets):
    paths = f.contributions(manifest)
    installed = SPEC / "presets/lewo"
    for relative in ["preset.yml", *paths.values()]:
        require((source / relative).read_bytes() == (root / installed / relative).read_bytes(),
                f"Installed copy differs for {relative}")
    registry = read(root / SPEC / "presets/.registry")["presets"]["lewo"]
    require(registry["enabled"] and registry["priority"] == 5, "Unexpected preset selection")
    commands = {name for kind, name in paths if kind == "command"}
    require(registry["source"] == "local" and registry["version"] == manifest["preset"]["version"]
            and registry["manifest_hash"] == "sha256:" + f.sha256(source / "preset.yml"),
            "Unexpected preset provenance")
    for key, names in (("registered_commands", commands),
                       ("registered_skills", {name.replace(".", "-") for name in commands})):
        entries = registry[key]
        require(set(entries) == set(targets.skills) and all(sorted(v) == sorted(names) for v in entries.values()),
                "Unexpected command registration")
    checked = []
    for kind, name in paths:
        if kind == "command":
            for agent, path in targets.skills.items():
                output = root / path / name.replace(".", "-") / "SKILL.md"
                f.compare_skill(source, output, agent, manifest, name.removeprefix("speckit."))
                checked.append(str(output.relative_to(root)))
        else:
            artifact = execute(root, ["cli", "artifact", "info", "template:" + name, "--json"])
            payload = execute(root, ["with", "bash", ".specify/scripts/bash/resolve-template.sh",
                                     name, "--json"])
            f.compare_resolution(root, source, name, json.loads(artifact), json.loads(payload))
            checked.append(name)
    return checked


def execute(root, args):
    cli = [sys.executable, "-IB", Path(sys.prefix) / "bin/specify"]
    command = cli + args[1:] if args[0] == "cli" else args[1:]
    env = dict(os.environ, SPECKIT_PYTHON_EXECUTABLE=sys.executable, PYTHONDONTWRITEBYTECODE="1")
    result = subprocess.run(command, cwd=root, env=env, text=True, capture_output=True,
                            stdin=subprocess.DEVNULL, timeout=45)
    require(not result.returncode, f"{' '.join(args)} failed: {result.stderr or result.stdout}")
    return result.stdout


def shared_files(targets):
    """Derive the Bash and template inventory from the pinned wheel."""
    from specify_cli import shared_infra as infra

    from specify_cli._invocation_style import get_invocation_prefix

    prefix = get_invocation_prefix(targets.default, True)
    package = Path(infra.__file__).parent
    core = package / "core_pack"
    files = {".specify/.gitignore": infra.SPECIFY_GITIGNORE_CONTENT.encode(),
             ".specify/scripts/bash/markdown_sections.py": (package / "markdown_sections.py").read_bytes()}
    for path in [*core.glob("scripts/bash/*.sh"), *core.glob("templates/*.md")]:
        text = infra.IntegrationBase.resolve_command_refs(path.read_text(), "-", prefix)
        if path.suffix == ".sh":
            text = infra._resolve_dynamic_command_refs(text, "-", prefix)
        files[str(SPEC / path.relative_to(core))] = text.encode()
    return files, {p.stem for p in core.glob("commands/*.md")}


def check_stock_skills(root, manifest, targets):
    """Also reject changes to upstream skills paired with edited manifest hashes."""
    import yaml
    from specify_cli.integrations import get_integration

    for key in targets.skills:
        agent = get_integration(key)
        for path in agent.list_command_templates():
            if ("command", "speckit." + path.stem) in f.contributions(manifest):
                continue
            raw = path.read_text()
            name = "speckit-" + path.stem
            description = yaml.safe_load(raw.split("---", 2)[1])["description"]
            header = agent._render_core_skill_frontmatter(name, description, f"templates/commands/{path.name}")
            processed = agent.process_template(raw, key, "sh", "$ARGUMENTS", project_root=root, invoke_separator="-")
            body = processed.split("---", 2)[2]
            text = agent.post_process_skill_content(f"---\n{header}\n---\n{body}")
            require((agent.skills_dest(root) / name / "SKILL.md").read_bytes() == text.encode(),
                    f"Unexpected bundled {key} skill {name}")


def managed(root, targets):
    """Reserve only Spec Kit output directories and metadata."""
    names = set()
    _, commands = shared_files(targets)
    for folder in [SPEC, *targets.skills.values()]:
        base = root / folder
        require(base.resolve() == base, f"Unsafe directory {folder}")
        if folder == SPEC:
            paths = [base / name for name in (".gitignore", "integration.json", "init-options.json",
                                              "scripts", "templates", "presets", "integrations")]
            for name in ("extensions", "extensions.yml", "overrides"):
                require(not (base / name).is_symlink() and not (base / name).exists(),
                        f"Review unsupported {base / name} before proceeding")
        else:
            # Skills and their siblings can contain user files. Only claim known outputs.
            paths = []
            for name in commands:
                skill = base / ("speckit-" + name)
                require(not skill.is_symlink() and (not skill.exists() or skill.is_dir()),
                        f"Unsafe skill directory {skill}")
                require(not (skill / "SKILL.md").is_dir(), f"Unexpected directory in {skill}")
                paths.append(skill / "SKILL.md")
        for path in paths:
            require(not path.is_symlink(), f"Unsafe managed link {path}")
            for item in (path, *path.rglob("*")):
                require(not item.is_symlink(), f"Unsafe managed link {item}")
                if item.exists() and not item.is_dir():
                    require(item.is_file() and item.stat().st_nlink == 1, f"Unexpected managed path {item}")
                    names.add(str(item.relative_to(root)))
    return names


def inspect(root, names, version, targets):
    shared, commands = shared_files(targets)
    expected = {".specify/integration.json", ".specify/init-options.json", ".specify/presets/.registry"}
    for agent in (*targets.skills, "speckit"):
        filename = f".specify/integrations/{agent}.manifest.json"
        expected.add(filename)
        info = f.inspect_manifest(root, root / filename)
        require(not info["drift"], f"Managed drift in {agent}: {info['drift']}. Review before replacement.")
        require(read(root / filename)["integration"] == agent and info["version"] == version,
                f"Wrong integration or version in {filename}")
        files = set(shared) if agent == "speckit" else {
            str(targets.skills[agent] / ("speckit-" + name) / "SKILL.md") for name in commands}
        require(files == set(info["recorded"]), f"Unexpected inventory in {filename}")
        expected.update(files)
    for name, data in shared.items():
        require((root / name).read_bytes() == data, f"Unexpected shared file {name}")
        if name.endswith(".sh"):
            require(os.access(root / name, os.X_OK), f"Missing executable bit on {name}")
    integration = read(root / SPEC / "integration.json")
    options = read(root / SPEC / "init-options.json")
    require(integration["integration_state_schema"] == 1
            and integration["integration"] == integration["default_integration"] == targets.default
            and integration["installed_integrations"] == list(targets.skills)
            and integration["integration_settings"] == {
                agent: dict(script="sh", invoke_separator="-") for agent in targets.skills}
            and integration["version"] == options["speckit_version"] == version
            and options["ai"] == options["integration"] == targets.default and options["script"] == "sh"
            and options["ai_skills"] is True, "Unexpected integration settings")
    registry = read(root / SPEC / "presets/.registry")
    require(registry["schema_version"] == "1.0" and set(registry["presets"]) == {"lewo"},
            "Unexpected preset registry")
    for path in (root / SPEC / "presets/lewo").rglob("*"):
        if path.is_file():
            expected.add(str(path.relative_to(root)))
    require(expected == names, f"Unexpected installed files: {sorted(expected ^ names)}")
    for name in names:
        portable(name, (root / name).read_bytes())


def verify(root, manifest, release, targets, source=None):
    inspect(root, managed(root, targets), release.cli_version, targets)
    f.preset_manifest(root / SPEC / "presets/lewo", release)
    check_stock_skills(root, manifest, targets)
    return effective(root, manifest, source or root / SOURCE, targets)


def protected(root, excluded):
    state = {}
    # Native .gitignore can hide an existing local pointer during the first install.
    files = git(root, "ls-files", "-z", "--cached", "--others", "--exclude-standard")
    for name in set(files.split("\0")) | {".specify/feature.json"}:
        if not name or name in excluded:
            continue
        path = root / name
        if path.is_symlink():
            state[name] = os.readlink(path)
        elif path.is_file():
            state[name] = (path.stat().st_mode, f.sha256(path))
        else:
            state[name] = None
    return state


def render(stage, source, targets):
    (stage / SPEC).mkdir()
    execute(stage, ["cli", "preset", "add", "--dev", str(source), "--priority", "5"])
    for key in targets.skills:
        execute(stage, ["cli", "integration", "install", key, "--script", "sh"])
    # v1.5.0 registers enabled presets and updates hashes when selecting each agent.
    for key in targets.skills:
        execute(stage, ["cli", "integration", "use", key])
    if next(reversed(targets.skills)) != targets.default:
        execute(stage, ["cli", "integration", "use", targets.default])


def reviewed(root, current, desired):
    # A worktree git diff can refresh the real index even with --no-optional-locks.
    scope = sorted(current | desired)
    entries = git(root, "ls-tree", "-rz", "HEAD", "--", *scope)
    expected = {}
    for entry in entries.split("\0"):
        if entry:
            metadata, name = entry.split("\t", 1)
            expected[name] = metadata
    hashes = git(root, "hash-object", "--no-filters", "--", *sorted(current)).splitlines()
    actual = {}
    for name, digest in zip(sorted(current), hashes, strict=True):
        mode = "100755" if (root / name).stat().st_mode & 0o100 else "100644"
        actual[name] = f"{mode} blob {digest}"
    require(actual == expected and not git(root, "diff", "--cached", "--name-only", "HEAD", "--", *scope),
            "Uncommitted managed changes. Review the Git diff before refreshing.")


def native_removals(root, current, removed):
    """Run uninstall only on verified copies. Never give it access to user skill trees."""
    allowed = set()
    with tempfile.TemporaryDirectory(prefix="lewo-uninstall-") as tmp:
        stage = Path(tmp)
        for name in current:
            (stage / name).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(root / name, stage / name)
        for agent in sorted(removed):
            path = SPEC / "integrations" / f"{agent}.manifest.json"
            allowed.add(str(path))
            allowed.update(read(stage / path)["files"])
            execute(stage, ["cli", "integration", "uninstall", agent])
        missing = {name for name in current if not (stage / name).is_file()}
        require(missing == allowed, "Native uninstall disagrees with verified manifests")
    return allowed


def install(root, manifest, release, targets, dry, report):
    current = managed(root, targets)
    report.update(dry_run=dry, changes=[], removals=[], added=[], removed=[])
    if current:
        try:
            report["checked"] = verify(root, manifest, release, targets)
            return
        except (ValueError, FileNotFoundError, KeyError) as error:
            report["previous"] = str(error)
    with tempfile.TemporaryDirectory(prefix="lewo-spec-") as tmp:
        stage = Path(tmp)
        render(stage, root / SOURCE, targets)
        desired = managed(stage, targets)
        verify(stage, manifest, release, targets, root / SOURCE)
        require({str(p.relative_to(stage)) for p in stage.rglob("*") if p.is_file()} == desired,
                "Upstream generated files outside the installation scope")

        def content(folder, name):
            path = folder / name
            return portable(name, path.read_bytes()), path.stat().st_mode & 0o111

        changes = sorted(name for name in desired if name not in current
                         or content(root, name) != content(stage, name))
        report.update(changes=changes, added=list(targets.skills) if not current else [])
        removals = set()
        if current:
            state = read(root / SPEC / "integration.json")
            previous = integrations(state["installed_integrations"], state["default_integration"])
            old_files = managed(root, previous)
            require(current <= old_files, f"Unowned installation targets: {sorted(current - old_files)}")
            current = old_files
            removed = previous.skills.keys() - targets.skills.keys()
            report.update(added=sorted(targets.skills.keys() - previous.skills.keys()),
                          removed=sorted(removed), previous_default=previous.default)
            for agent in (*previous.skills, "speckit"):
                path = root / SPEC / "integrations" / f"{agent}.manifest.json"
                drift = f.manifest_drift(root, path)
                require(not drift, f"Managed drift: {drift}. Review and isolate old output first.")
            reviewed(root, current, desired)
            registry = root / SPEC / "presets/.registry"
            require(registry.is_file(), "Incomplete previous installation")
            installed = root / SPEC / "presets/lewo"
            old_version = state["version"]
            if old_version == release.cli_version:
                # Validate old outputs against their own installed source before a preset refresh.
                old = f.preset_manifest(installed, release)
                verify(root, old, release, previous, installed)
                if removed:
                    removals = native_removals(root, current, removed)
        require(current - desired == removals, "Unverified obsolete files. Review separately.")
        report.update(removals=sorted(removals))
        require(changes, "Installed configuration failed verification. See previous error.")
        if dry:
            return
        before = protected(root, desired | removals)
        for name in changes:
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmpfile:
                replacement = Path(tmpfile.name)
            try:
                shutil.copy(stage / name, replacement)
                replacement.replace(path)
            finally:
                replacement.unlink(missing_ok=True)
        for name in sorted(removals):
            (root / name).unlink()
        report["checked"] = verify(root, manifest, release, targets)
        after = protected(root, desired | removals)
        changed = sorted(k for k in before.keys() | after.keys() if before.get(k) != after.get(k))
        require(not changed, f"Protected paths changed: {changed}. Discard candidate.")


def main(root):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=["status", "verify", "install", "check-updates"])
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--json", action="store_true", help="Compact JSON")
    args = parser.parse_args()
    if args.dry_run and args.action != "install":
        parser.error("--dry-run requires install")
    report = dict(action=args.action)
    try:
        identity(root)
        require(git(Path.cwd(), "rev-parse", "--show-toplevel") == str(root), "Run in the owning checkout")
        for name in ("foundation.py", "pyproject.toml", "uv.lock", ".venv", ".venv/bin",
                     ".venv/pyvenv.cfg", ".venv/bin/specify"):
            path = root / TOOLS / name
            require(path.resolve() == path, f"Unexpected tooling link {path}")
        project, lock, release = config(root)
        report.update(tag=release.tag, revision=release.revision)
        if args.action == "check-updates":
            report["latest"] = discovery(root, release)
            require(report["latest"]["decision"] != "integrity-conflict", "Upstream tag moved")
        else:
            env = root / TOOLS / ".venv"
            python = env / "bin/python"
            require(python.is_file() and (env / "pyvenv.cfg").is_file(), "Run tooling/speckit/runtime sync")
            if Path(sys.executable) != python:
                clean = {k: os.environ[k] for k in ("PATH", "HOME", "LANG") if k in os.environ}
                os.execve(python, [python, "-IB", root / "scripts/speckit", *sys.argv[1:]], clean)
            require(Path(sys.prefix) == env, "Unexpected Python environment")
            f.validate_runtime(project, lock, release)
            f.verify_cli_version(release, json.loads(execute(root, ["cli", "version", "--json"])))
            manifest = f.preset_manifest(root / SOURCE, release)
            report.update(python=sys.version.split()[0], contributions=len(f.contributions(manifest)))
            targets = configured(project)
            report.update(enabled=list(targets.skills), default=targets.default)
            if args.action == "status":
                installed = root / SPEC / "integration.json"
                names = managed(root, targets)
                report.update(installed=read(installed) if installed.is_file() else None, files=len(names))
            if args.action == "install":
                install(root, manifest, release, targets, args.dry_run, report)
            else:
                report["checked"] = verify(root, manifest, release, targets)
        report["ok"] = True
    except (OSError, ValueError, KeyError, IndexError, TypeError, ImportError, StopIteration, RuntimeError,
            AttributeError, subprocess.SubprocessError) as error:
        report.update(ok=False, error=str(error) or type(error).__name__)
    print(json.dumps(report, indent=None if args.json else 2))
    return 0 if report["ok"] else 1
