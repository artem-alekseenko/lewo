"""Read-only checks for the proposed Spec Kit foundation."""

import argparse
from dataclasses import dataclass
import hashlib
from importlib.metadata import PackageNotFoundError, distribution
import json
from pathlib import Path, PureWindowsPath
import re
import subprocess
import sys
import tomllib
from urllib.request import urlopen

ROOT = Path(__file__).resolve().parent
TAG = re.compile(r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)")
COMMIT = re.compile(r"[a-f0-9]{40}")

CONTRIBUTIONS = {
    ("command", "speckit.plan"): "commands/speckit.plan.md",
    ("template", "plan-template"): "templates/plan-template.md",
    ("command", "speckit.clarify"): "commands/speckit.clarify.md",
    ("command", "speckit.specify"): "commands/speckit.specify.md",
    ("template", "spec-template"): "templates/spec-template.md",
    ("command", "speckit.tasks"): "commands/speckit.tasks.md",
    ("command", "speckit.analyze"): "commands/speckit.analyze.md",
    ("template", "tasks-template"): "templates/tasks-template.md",
}
SKILLS = {
    "codex": Path(".agents/skills/speckit-tasks/SKILL.md"),
    "cursor-agent": Path(".cursor/skills/speckit-tasks/SKILL.md"),
}


def stable_version(tag):
    match = TAG.fullmatch(tag) if isinstance(tag, str) else None
    if match is None:
        raise ValueError(f"Expected a stable vMAJOR.MINOR.PATCH release tag, got {tag!r}")
    return tuple(map(int, match.groups()))


@dataclass(frozen=True)
class Release:
    repository: str
    tag: str
    revision: str

    def __post_init__(self):
        if self.repository != "https://github.com/github/spec-kit.git":
            raise ValueError("Expected the official github/spec-kit Git repository")
        stable_version(self.tag)
        if not COMMIT.fullmatch(self.revision):
            raise ValueError("Expected a full upstream Git commit hash")

    @property
    def cli_version(self):
        return self.tag[1:]


def read_toml(path):
    with path.open("rb") as stream:
        return tomllib.load(stream)


def configured_release(project, lock):
    settings = project["tool"]
    source = settings["uv"]["sources"]["specify-cli"]
    release_policy = settings["lewo-speckit"]
    if release_policy["release-policy"] != "github-latest-stable":
        raise ValueError("Unknown Spec Kit release discovery policy")
    release = Release(source["git"], release_policy["release-tag"], source["rev"])
    package = next(entry for entry in lock["package"] if entry["name"] == "specify-cli")
    expected = f"{release.repository}?rev={release.revision}#{release.revision}"
    if package["source"].get("git") != expected or package["version"] != release.cli_version:
        raise ValueError("Spec Kit lock version or revision differs from the configured release")
    return release


def published_tag(repository, data):
    if not isinstance(data, dict) or data.get("draft") is not False or data.get("prerelease") is not False:
        raise ValueError("GitHub returned a draft, prerelease or incomplete release record")
    tag = data.get("tag_name")
    stable_version(tag)
    if data.get("html_url") != f"{repository.removesuffix('.git')}/releases/tag/{tag}":
        raise ValueError("Release URL differs from the expected repository and tag")
    return tag


def latest_stable(repository, open_url=urlopen):
    slug = repository.removeprefix("https://github.com/").removesuffix(".git")
    url = f"https://api.github.com/repos/{slug}/releases/latest"
    try:
        with open_url(url, timeout=20) as response:
            data = json.load(response)
        published_tag(repository, data)
        return data
    except (OSError, ValueError) as error:
        raise ValueError(f"Stable release discovery failed at {url}: {error}") from error


def tag_commit(remote_refs, tag):
    ref = f"refs/tags/{tag}"
    refs = {}
    for line in remote_refs.splitlines():
        sha, _, name = line.partition("\t")
        if name not in (ref, ref + "^{}") or name in refs or not COMMIT.fullmatch(sha):
            raise ValueError(f"Unexpected Git tag record: {line!r}")
        refs[name] = sha
    if ref not in refs:
        raise ValueError(f"Git tag {tag} is missing")
    return refs.get(ref + "^{}", refs[ref])


def verify_cli_version(release, payload):
    if payload.get("cli_version") != release.cli_version:
        raise ValueError(f"CLI reports {payload.get('cli_version')!r}, expected {release.cli_version}")


def verify_release(release, metadata, remote_refs, cli_payload):
    tag = published_tag(release.repository, metadata)
    if tag != release.tag:
        raise ValueError(f"Official stable release {tag} differs from {release.tag}")
    actual = tag_commit(remote_refs, release.tag)
    if actual != release.revision:
        raise ValueError(f"{release.tag} resolves to {actual}, expected {release.revision}")
    verify_cli_version(release, cli_payload)


def is_newer(candidate, accepted):
    return stable_version(candidate) > stable_version(accepted)


def validate_runtime(project, lock, release):
    expected_python = project["project"]["requires-python"].removeprefix("==")
    if sys.implementation.name != "cpython" or ".".join(map(str, sys.version_info[:3])) != expected_python:
        raise ValueError(f"Invalid Spec Kit runtime, expected CPython {expected_python}")
    try:
        import yaml
    except ImportError as error:
        raise ValueError("Spec Kit runtime requires PyYAML. Run runtime sync.") from error
    expected_yaml = next(entry["version"] for entry in lock["package"] if entry["name"] == "pyyaml")
    if yaml.__version__ != expected_yaml:
        raise ValueError(f"Spec Kit runtime requires locked PyYAML {expected_yaml}, found {yaml.__version__}")
    try:
        installed = distribution("specify-cli")
    except PackageNotFoundError as error:
        raise ValueError("The locked Spec Kit CLI is missing. Run runtime sync.") from error
    origin = json.loads(installed.read_text("direct_url.json") or "{}")
    if (
        installed.version != release.cli_version
        or origin.get("url") != release.repository
        or origin.get("vcs_info", {}).get("commit_id") != release.revision
    ):
        raise ValueError("Installed Spec Kit version or Git revision differs from the lock")


def preset_manifest(source, release):
    import yaml
    from packaging.specifiers import SpecifierSet

    try:
        if (source.resolve() != source.absolute() or (source / "preset.yml").is_symlink()
                or any(path.is_symlink() for path in source.rglob("*"))):
            raise ValueError("Unsafe preset link")
        manifest = yaml.safe_load((source / "preset.yml").read_text())
        contributions = manifest["provides"]["templates"]
        paths = {(entry["type"], entry["name"]): entry["file"] for entry in contributions}
        if len(contributions) != len(CONTRIBUTIONS) or paths != CONTRIBUTIONS:
            raise ValueError("Incorrect LEWO preset contributions or paths")
        files = {str(path.relative_to(source)) for path in source.rglob("*") if not path.is_dir()}
        if files != {"preset.yml", *paths.values()}:
            raise ValueError("Missing or unexpected preset files")
        for entry in contributions:
            path = source / entry["file"]
            if entry.get("strategy") != "replace" or not path.is_file() or path.stat().st_size == 0:
                raise ValueError(f"Missing or invalid preset replacement {path}")
        identity = manifest["preset"]
        if manifest["schema_version"] != "1.0" or identity["id"] != "lewo" or not identity["version"]:
            raise ValueError("Invalid LEWO preset identity or schema")
        if release.cli_version not in SpecifierSet(manifest["requires"]["speckit_version"]):
            raise ValueError(f"Preset does not cover Spec Kit {release.cli_version}")
        return manifest
    except (OSError, KeyError, TypeError, ValueError, yaml.YAMLError) as error:
        raise ValueError(f"Invalid LEWO preset source at {source}: {error}") from error


def sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def unique_json_keys(pairs):
    values = {}
    for key, value in pairs:
        if key in values:
            raise ValueError(f"Duplicate JSON key {key!r}")
        values[key] = value
    return values


def inspect_manifest(checkout, manifest):
    try:
        document = json.loads(manifest.read_text(), object_pairs_hook=unique_json_keys)
    except ValueError as error:
        raise ValueError(f"Malformed integration manifest {manifest}: {error}") from error
    files = document.get("files") if isinstance(document, dict) else None
    if not isinstance(files, dict) or not files:
        raise ValueError(f"Invalid or empty integration manifest file mapping: {manifest}")

    root = checkout.resolve(strict=True)
    managed = {}
    for name, expected in files.items():
        parts = name.split("/")
        if (
            any(part in ("", ".", "..") for part in parts)
            or "\\" in name
            or PureWindowsPath(name).drive
            or any(ord(character) < 32 or ord(character) == 127 for character in name)
        ):
            raise ValueError(f"Invalid managed repository path {name!r} in {manifest}")
        if not isinstance(expected, str) or re.fullmatch(r"[0-9a-f]{64}", expected) is None:
            raise ValueError(f"Invalid managed SHA-256 for {name!r} in {manifest}")
        path = root
        for part in parts:
            path /= part
            if path.is_symlink():
                raise ValueError(f"Managed symlink path {name!r} is unsupported in {manifest}")
        if not path.resolve().is_relative_to(root):
            raise ValueError(f"Managed path {name!r} resolves outside checkout {root}")
        managed[name] = path

    # Check the whole inventory before opening any managed file.
    actual = {name: sha256(path) if path.is_file() else None for name, path in managed.items()}
    return {
        "version": document.get("version"),
        "recorded": files,
        "actual": actual,
        "drift": sorted(name for name in files if actual[name] != files[name]),
    }


def manifest_drift(checkout, manifest):
    return inspect_manifest(checkout, manifest)["drift"]


def compare_template(checkout, source, payload):
    expected_file = checkout / ".specify/presets/lewo/templates/tasks-template.md"
    canonical = source / CONTRIBUTIONS["template", "tasks-template"]
    if (
        payload.get("TASKS_TEMPLATE") != str(expected_file)
        or payload.get("TASKS_TEMPLATE_CONTENT", "").encode() != canonical.read_bytes()
        or expected_file.read_bytes() != canonical.read_bytes()
    ):
        raise ValueError("Effective Bash tasks template differs from the installed LEWO source")


def compare_resolution(checkout, source, name, artifact, payload):
    relative = CONTRIBUTIONS["template", name]
    installed = Path(".specify/presets/lewo") / relative
    active = [item for item in artifact["stack"] if item["active"]]
    canonical = (source / relative).read_bytes()
    if (len(active) != 1 or active[0].get("presetId") != "lewo"
            or active[0].get("strategy") != "replace" or active[0].get("sourcePath") != str(installed)
            or payload.get("TEMPLATE_NAME") != name or payload["TEMPLATE_CONTENT"].encode() != canonical
            or (checkout / installed).read_bytes() != canonical):
        raise ValueError(f"Unexpected resolution for {name}")


def compare_skill(source, output, agent, manifest, name="tasks"):
    import yaml

    command = source / CONTRIBUTIONS["command", "speckit." + name]
    _, frontmatter, body = command.read_text().split("---\n", 2)
    _, rendered_metadata, rendered = output.read_text().split("---\n", 2)
    source_metadata = yaml.safe_load(frontmatter)
    expected_metadata = {
        "name": "speckit-" + name,
        "description": source_metadata["description"],
        "compatibility": "Requires spec-kit project structure with .specify/ directory",
        "metadata": {
            "author": "github-spec-kit",
            "source": "preset:lewo",
            "version": manifest["preset"]["version"],
        },
    }
    if yaml.safe_load(rendered_metadata) != expected_metadata:
        raise ValueError(f"Unexpected {agent} {name} skill metadata")

    prefix = {"codex": "$", "cursor-agent": "/"}[agent]
    hook_example = (
        "- When constructing command invocations from hook command names, replace dots "
        f"(`.`) with hyphens (`-`). For example, `speckit.git.commit` → `{prefix}speckit-git-commit`.\n"
    )
    anchor = "- For each executable hook, output the following based on its `optional` flag:\n"
    if body.count(anchor) != 2:
        raise ValueError("Expected before and after hook sections in the preset command")
    expected_body = (
        body.replace("{SCRIPT}", ".specify/" + source_metadata["scripts"]["sh"])
        .replace("{ARGS}", "$ARGUMENTS")
        .replace(anchor, hook_example + anchor)
    )
    if name in ("specify", "clarify", "plan", "tasks", "analyze"):
        expected_body = expected_body.replace("`/memory/constitution.md`", "`.specify/memory/constitution.md`")
        for target in ("specify", "plan", "tasks", "clarify"):
            expected_body = expected_body.replace(f"__SPECKIT_COMMAND_{target.upper()}__",
                                                  f"{prefix}speckit-{target}")
    expected = f"\n# Speckit {name.title()} Skill\n\n" + expected_body.removeprefix("\n")
    if rendered != expected:
        raise ValueError(f"Unexpected {agent} {name} skill body")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("check", choices=["runtime-check", "discover", "release"])
    parser.add_argument("--metadata", type=Path, help="Previously captured official release JSON")
    args = parser.parse_args()
    if (args.check == "release") != (args.metadata is not None):
        parser.error("release requires --metadata with the captured official release JSON")
    try:
        project = read_toml(ROOT / "pyproject.toml")
        lock = read_toml(ROOT / "uv.lock")
        release = configured_release(project, lock)
        validate_runtime(project, lock, release)
        if args.check == "discover":
            metadata = latest_stable(release.repository)
            metadata["newer_than_configured"] = is_newer(metadata["tag_name"], release.tag)
            print(json.dumps(metadata, indent=2))
        elif args.check == "release":
            metadata = json.loads(args.metadata.read_text())
            ref = f"refs/tags/{release.tag}"
            refs = subprocess.check_output(
                ["git", "ls-remote", "--exit-code", release.repository, ref, ref + "^{}"], text=True,
            )
            cli = subprocess.check_output([ROOT / "runtime", "cli", "version", "--json"], text=True)
            verify_release(release, metadata, refs, json.loads(cli))
            print(json.dumps({
                "tag": release.tag, "revision": release.revision, "cli_version": release.cli_version,
                "published_at": metadata["published_at"], "url": metadata["html_url"],
            }, indent=2))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
