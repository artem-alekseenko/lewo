"""Deterministic checks. No network, agent service or Temporal dependency."""

from copy import deepcopy
from io import BytesIO
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import Mock, patch
from urllib.error import URLError

from foundation import (
    ROOT, SKILLS, Release, compare_skill, compare_template, configured_release, is_newer, latest_stable,
    manifest_drift, preset_manifest, read_toml, sha256, tag_commit, validate_runtime, verify_release,
)
from verify_prototype import integration_snapshot, reconcile_preset, refresh_legacy


class ReleaseTests(unittest.TestCase):
    def setUp(self):
        self.release = Release("https://github.com/github/spec-kit.git", "v4.8.2", "a" * 40)
        self.cli = {"cli_version": "4.8.2"}
        self.metadata = {
            "tag_name": self.release.tag,
            "html_url": "https://github.com/github/spec-kit/releases/tag/v4.8.2",
            "draft": False,
            "prerelease": False,
        }
        self.ref = f"refs/tags/{self.release.tag}"
        self.lightweight = f"{self.release.revision}\t{self.ref}\n"
        self.annotated = f"{'b' * 40}\t{self.ref}\n{self.release.revision}\t{self.ref}^{{}}\n"

    def discover(self, data):
        request = Mock(return_value=BytesIO(json.dumps(data).encode()))
        result = latest_stable(self.release.repository, request)
        request.assert_called_once_with("https://api.github.com/repos/github/spec-kit/releases/latest", timeout=20)
        return result

    def test_published_stable_release(self):
        self.assertEqual(self.discover(self.metadata), self.metadata)
        verify_release(self.release, self.metadata, self.lightweight, self.cli)
        verify_release(self.release, self.metadata, self.annotated, self.cli)
        self.assertEqual(tag_commit(self.annotated, self.release.tag), self.release.revision)

    def test_draft_excluded(self):
        with self.assertRaisesRegex(ValueError, "draft"):
            self.discover(dict(self.metadata, draft=True))

    def test_prerelease_excluded_even_when_flags_are_wrong(self):
        with self.assertRaisesRegex(ValueError, "prerelease"):
            self.discover(dict(self.metadata, prerelease=True))
        with self.assertRaisesRegex(ValueError, "stable vMAJOR"):
            self.discover(dict(self.metadata, tag_name="v4.8.2-rc.1"))

    def test_discovery_unavailable(self):
        offline = Mock(side_effect=URLError("fixture offline"))
        with self.assertRaisesRegex(ValueError, "discovery failed.*fixture offline"):
            latest_stable(self.release.repository, offline)

    def test_unexpected_tag_and_revision(self):
        wrong_revision = self.lightweight.replace(self.release.revision, "b" * 40)
        with self.assertRaisesRegex(ValueError, "resolves to"):
            verify_release(self.release, self.metadata, wrong_revision, self.cli)
        wrong_tag = dict(self.metadata, tag_name="v4.8.3", html_url=self.metadata["html_url"][:-1] + "3")
        with self.assertRaisesRegex(ValueError, "differs"):
            verify_release(self.release, wrong_tag, self.lightweight, self.cli)

    def test_incorrect_cli_version(self):
        with self.assertRaisesRegex(ValueError, "CLI reports"):
            verify_release(self.release, self.metadata, self.lightweight, {"cli_version": "4.8.1"})

    def test_newer_candidate_fails_without_changing_configured_lock(self):
        configuration = ROOT / "pyproject.toml"
        lock_file = ROOT / "uv.lock"
        before = configuration.read_bytes(), lock_file.read_bytes()
        project, lock = read_toml(configuration), read_toml(lock_file)
        accepted_fixture = configured_release(project, lock)
        version = list(map(int, accepted_fixture.cli_version.split(".")))
        version[-1] += 1
        candidate_tag = "v" + ".".join(map(str, version))
        self.assertTrue(is_newer(candidate_tag, accepted_fixture.tag))
        self.assertFalse(is_newer(accepted_fixture.tag, candidate_tag))
        changed = deepcopy(project)
        changed["tool"]["lewo-speckit"]["release-tag"] = candidate_tag
        with self.assertRaisesRegex(ValueError, "lock version or revision differs"):
            configured_release(changed, lock)
        changed = deepcopy(lock)
        package = next(entry for entry in changed["package"] if entry["name"] == "specify-cli")
        package["source"]["git"] = package["source"]["git"].split("#")[0] + "#" + "0" * 40
        with self.assertRaisesRegex(ValueError, "lock version or revision differs"):
            configured_release(project, changed)
        self.assertEqual((configuration.read_bytes(), lock_file.read_bytes()), before)

    def test_incompatible_python(self):
        project, lock = read_toml(ROOT / "pyproject.toml"), read_toml(ROOT / "uv.lock")
        release = configured_release(project, lock)
        with patch("foundation.sys.version_info", (3, 11, 0)):
            with self.assertRaisesRegex(ValueError, "Invalid Spec Kit runtime"):
                validate_runtime(project, lock, release)


class PresetTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.checkout = Path(temporary.name)
        self.source = self.checkout / "preset"
        shutil.copytree(ROOT / "lewo-preset", self.source)
        self.release = configured_release(read_toml(ROOT / "pyproject.toml"), read_toml(ROOT / "uv.lock"))

    def test_missing_source(self):
        with self.assertRaisesRegex(ValueError, "Invalid LEWO preset source"):
            preset_manifest(self.source / "absent", self.release)

    def test_invalid_preset_manifest(self):
        (self.source / "preset.yml").write_text("preset: [invalid\n")
        with self.assertRaisesRegex(ValueError, "Invalid LEWO preset source"):
            preset_manifest(self.source, self.release)

    def test_incorrect_contribution_path(self):
        manifest = self.source / "preset.yml"
        manifest.write_text(manifest.read_text().replace("templates/tasks-template.md", "elsewhere/tasks.md"))
        with self.assertRaisesRegex(ValueError, "Incorrect LEWO preset contributions or paths"):
            preset_manifest(self.source, self.release)

    def test_effective_template_matches_exact_bytes(self):
        template = "templates/tasks-template.md"
        installed = self.checkout / ".specify/presets/lewo" / template
        installed.parent.mkdir(parents=True)
        shutil.copyfile(self.source / template, installed)
        payload = {"TASKS_TEMPLATE": str(installed), "TASKS_TEMPLATE_CONTENT": installed.read_text()}
        compare_template(self.checkout, self.source, payload)
        payload["TASKS_TEMPLATE_CONTENT"] += "\n"
        with self.assertRaisesRegex(ValueError, "differs"):
            compare_template(self.checkout, self.source, payload)

    def test_artifact_drift_detected_even_with_matching_generated_metadata(self):
        artifact = self.checkout / "SKILL.md"
        artifact.write_text("---\nname: speckit-tasks\n---\nChanged body\n")
        path = self.checkout / "manifest.json"
        path.write_text(json.dumps({"files": {"SKILL.md": sha256(artifact)}}))
        self.assertEqual(manifest_drift(self.checkout, path), [])
        manifest = preset_manifest(self.source, self.release)
        with self.assertRaisesRegex(ValueError, "Unexpected codex tasks skill metadata"):
            compare_skill(self.source, artifact, "codex", manifest)
        artifact.write_text("Unrecorded modification\n")
        self.assertEqual(manifest_drift(self.checkout, path), ["SKILL.md"])
        artifact.unlink()
        self.assertEqual(manifest_drift(self.checkout, path), ["SKILL.md"])


class ManifestBoundaryTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.outside = Path(temporary.name) / "outside.txt"
        self.outside.write_text("Harmless fixture outside the checkout\n")
        self.checkout = Path(temporary.name) / "checkout"
        self.checkout.mkdir()
        self.path = self.checkout / "assets/managed.md"
        self.path.parent.mkdir()
        self.path.write_text("Managed fixture\n")
        self.manifest = self.checkout / "manifest.json"
        self.good_hash = sha256(self.path)
        self.outside_hash = sha256(self.outside)

    def write_files(self, files):
        self.manifest.write_text(json.dumps({"files": files}))

    def rejected_without_reading(self, files, error):
        self.write_files(files)
        with patch("foundation.sha256") as read_managed_content:
            with self.assertRaisesRegex(ValueError, error):
                manifest_drift(self.checkout, self.manifest)
            read_managed_content.assert_not_called()

    def test_matching_relative_path(self):
        self.write_files({"assets/managed.md": self.good_hash})
        self.assertEqual(manifest_drift(self.checkout, self.manifest), [])

    def test_mismatching_relative_path(self):
        self.write_files({"assets/managed.md": "0" * 64})
        self.assertEqual(manifest_drift(self.checkout, self.manifest), ["assets/managed.md"])

    def test_missing_managed_file(self):
        self.path.unlink()
        self.write_files({"assets/managed.md": self.good_hash})
        self.assertEqual(manifest_drift(self.checkout, self.manifest), ["assets/managed.md"])

    def test_absolute_path(self):
        self.rejected_without_reading({str(self.outside): self.outside_hash}, "Invalid managed repository path")

    def test_parent_traversal_even_with_matching_hash(self):
        self.rejected_without_reading({"../outside.txt": self.outside_hash}, "Invalid managed repository path")

    def test_external_file_symlink_even_with_matching_hash(self):
        (self.checkout / "link.txt").symlink_to(self.outside)
        self.rejected_without_reading({"link.txt": self.outside_hash}, "Managed symlink path")

    def test_nested_external_directory_symlink(self):
        (self.path.parent / "linked").symlink_to(self.outside.parent, target_is_directory=True)
        self.rejected_without_reading({"assets/linked/outside.txt": self.outside_hash}, "Managed symlink path")

    def test_in_checkout_symlink_is_also_unsupported(self):
        (self.checkout / "link.txt").symlink_to(self.path)
        self.rejected_without_reading({"link.txt": self.good_hash}, "Managed symlink path")

    def test_noncanonical_path_aliases_are_rejected(self):
        for alias in ("assets//managed.md", "assets/./managed.md", r"C:\assets\managed.md", "assets/\u0000"):
            with self.subTest(alias=alias):
                self.rejected_without_reading(
                    {"assets/managed.md": self.good_hash, alias: self.good_hash}, "Invalid managed repository path",
                )

    def test_duplicate_json_path_identity(self):
        record = f'"assets/managed.md": "{self.good_hash}"'
        self.manifest.write_text('{"files": {' + record + ", " + record + "}}")
        with patch("foundation.sha256") as read_managed_content:
            with self.assertRaisesRegex(ValueError, "Duplicate JSON key"):
                manifest_drift(self.checkout, self.manifest)
            read_managed_content.assert_not_called()

    def test_invalid_expected_hash(self):
        for digest in ("wrong", 123, None):
            with self.subTest(digest=digest):
                self.rejected_without_reading({"assets/managed.md": digest}, "Invalid managed SHA-256")

    def test_invalid_file_mapping(self):
        self.rejected_without_reading(["assets/managed.md"], "Invalid or empty integration manifest file mapping")

    def test_empty_file_mapping(self):
        self.rejected_without_reading({}, "Invalid or empty integration manifest file mapping")


class RefreshPreflightTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.checkout = Path(temporary.name)
        self.manifests = self.checkout / ".specify/integrations"
        self.manifests.mkdir(parents=True)
        self.source = self.checkout / "preset"
        self.source.mkdir()
        self.input = self.source / "reviewed.md"
        self.input.write_text("Reviewed preset fixture\n")
        recorded = {}
        customized = {}
        for name in (*SKILLS, "speckit"):
            default = self.checkout / f"{name}-default.md"
            default.write_text("Reviewed standard fixture\n")
            files = {default.name: sha256(default)}
            if name == "cursor-agent":
                custom = self.checkout / "cursor-custom.md"
                custom.write_text("Original standard fixture\n")
                files[custom.name] = sha256(custom)
                custom.write_text("Reviewed LEWO customization\n")
                customized[custom.name] = sha256(custom)
            recorded[name] = files
            self.write_manifest(name, files)
        self.reviewed = {
            "legacy_version": "fixture",
            "manifests": recorded,
            "customized": customized,
            "preset": {self.input.name: sha256(self.input)},
        }
        self.sk = Mock()

    def write_manifest(self, name, files):
        (self.manifests / f"{name}.manifest.json").write_text(json.dumps({"version": "fixture", "files": files}))

    def refresh(self):
        refresh_legacy(self.reviewed, self.source, integration_snapshot(self.checkout), list(SKILLS), self.sk)

    def assert_refresh_blocked(self, message):
        with self.assertRaisesRegex(ValueError, message):
            self.refresh()
        self.sk.assert_not_called()

    def test_reviewed_managed_input_permits_refresh(self):
        self.refresh()
        self.assertEqual(self.sk.call_count, 2)
        self.sk.assert_any_call("refresh-core-codex", "integration", "upgrade", "codex", "--force")
        self.sk.assert_any_call("refresh-core-cursor-agent", "integration", "upgrade", "cursor-agent", "--force")

    def test_extra_modification_blocks_refresh(self):
        (self.checkout / "cursor-agent-default.md").write_text("Unreviewed modification\n")
        self.assert_refresh_blocked("Unreviewed legacy managed bytes.*cursor-agent-default.md")

    def test_changed_reviewed_customization_blocks_refresh(self):
        (self.checkout / "cursor-custom.md").write_text("Unreviewed customization\n")
        self.assert_refresh_blocked("Unreviewed legacy managed bytes.*cursor-custom.md")

    def test_missing_manifest_entry_blocks_refresh(self):
        files = dict(self.reviewed["manifests"]["cursor-agent"])
        del files["cursor-custom.md"]
        self.write_manifest("cursor-agent", files)
        self.assert_refresh_blocked("Unreviewed legacy manifest inventory")

    def test_unexpected_manifest_entry_blocks_refresh(self):
        extra = self.checkout / "unexpected.md"
        extra.write_text("Unreviewed managed file\n")
        files = dict(self.reviewed["manifests"]["cursor-agent"])
        files[extra.name] = sha256(extra)
        self.write_manifest("cursor-agent", files)
        self.assert_refresh_blocked("Unreviewed legacy manifest inventory")

    def test_missing_reviewed_preset_input_blocks_refresh(self):
        self.input.unlink()
        self.assert_refresh_blocked("Missing or altered reviewed preset input")

    def reconciliation_snapshots(self):
        for name, skill in SKILLS.items():
            path = self.checkout / skill
            path.parent.mkdir(parents=True)
            path.write_text("Core skills fixture\n")
            clean = {name: sha256(self.checkout / name) for name in self.reviewed["manifests"][name]}
            self.write_manifest(name, {**clean, str(skill): sha256(path)})
        core = integration_snapshot(self.checkout)
        skill = self.checkout / SKILLS["cursor-agent"]
        skill.write_text("Rendered skills fixture\n")
        return core, integration_snapshot(self.checkout)

    def test_authorized_reconciliation_requires_effective_skill_check(self):
        core, before = self.reconciliation_snapshots()
        with patch("verify_prototype.compare_skill") as check_skill:
            reconcile_preset(self.checkout, self.source, {}, "cursor-agent", core, before, self.sk)
        self.assertEqual(check_skill.call_count, 2)
        self.sk.assert_called_once_with("reconcile-active", "integration", "upgrade", "cursor-agent", "--force")

    def test_unexpected_reconciliation_change_blocks_force(self):
        core, before = self.reconciliation_snapshots()
        before["speckit"]["actual"]["speckit-default.md"] = "0" * 64
        before["speckit"]["recorded"]["speckit-default.md"] = "0" * 64
        with patch("verify_prototype.compare_skill"):
            with self.assertRaisesRegex(ValueError, "Unexpected reconciliation changes"):
                reconcile_preset(self.checkout, self.source, {}, "cursor-agent", core, before, self.sk)
        self.sk.assert_not_called()

    def test_effective_skill_rejection_blocks_reconciliation(self):
        core, before = self.reconciliation_snapshots()
        with patch("verify_prototype.compare_skill", side_effect=ValueError("Unexpected rendered skill")):
            with self.assertRaisesRegex(ValueError, "Unexpected rendered skill"):
                reconcile_preset(self.checkout, self.source, {}, "cursor-agent", core, before, self.sk)
        self.sk.assert_not_called()


class RuntimeBoundaryTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.scratch = Path(temporary.name).resolve()
        self.owner = self.scratch / "owning"
        self.other = self.scratch / "different"
        self.env = os.environ.copy()
        git_vars = subprocess.check_output(["git", "rev-parse", "--local-env-vars"], text=True).split()
        for name in (*git_vars, "GIT_NAMESPACE", "GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM"):
            self.env.pop(name, None)
        for checkout in (self.owner, self.other):
            subprocess.run(["git", "init", "-q", checkout], env=self.env, check=True)
        self.runtime = self.owner / "tooling/speckit/runtime"
        bin_dir = self.runtime.parent / ".venv/bin"
        bin_dir.mkdir(parents=True)
        shutil.copyfile(ROOT / "runtime", self.runtime)
        self.python_probe = self.scratch / "runtime-checked"
        self.env["RUNTIME_CHECK_PROBE"] = str(self.python_probe)
        self.script(bin_dir / "python", 'printf checked > "$RUNTIME_CHECK_PROBE"\n')
        self.script(bin_dir / "specify", 'pwd -P > "$1"\n')
        self.marker = self.scratch / "child-launched"

    def script(self, path, body):
        path.write_text("#!/bin/bash\n" + body)
        path.chmod(0o755)

    def launch(self, cwd, mode="with", **overrides):
        child = ["bash", "-c", 'pwd -P > "$1"', "probe"] if mode == "with" else []
        return subprocess.run(
            ["bash", "--noprofile", "--norc", self.runtime, mode, *child, self.marker],
            cwd=cwd, env={**self.env, **overrides}, capture_output=True, text=True,
        )

    def assert_blocked(self, result, message):
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn(message, result.stderr)
        self.assertFalse(self.python_probe.exists(), "Runtime validation subprocess was reached")
        self.assertFalse(self.marker.exists(), "Requested child process was reached")

    def test_owning_checkout_launches_child(self):
        result = self.launch(self.owner, "cli")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(self.python_probe.exists())
        self.assertEqual(self.marker.read_text().strip(), str(self.owner))

    def test_owning_subdirectory_keeps_cwd_in_fresh_shell(self):
        subdirectory = self.runtime.parent
        result = self.launch(subdirectory)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.marker.read_text().strip(), str(subdirectory))

    def test_different_checkout_blocks_both_children(self):
        for mode in ("cli", "with"):
            with self.subTest(mode=mode):
                self.assert_blocked(self.launch(self.other, mode), "runtime belongs to")

    def test_outside_repository_blocks_child(self):
        self.assert_blocked(self.launch(self.scratch), "must be inside the same Git checkout")

    def test_git_overrides_block_child_before_root_lookup(self):
        self.assert_blocked(
            self.launch(self.other, GIT_DIR=str(self.owner / ".git"), GIT_WORK_TREE=str(self.owner)),
            "inherited Git override",
        )
        self.assert_blocked(
            self.launch(self.owner, GIT_INDEX_FILE=str(self.other / ".git/index")),
            "inherited Git override GIT_INDEX_FILE",
        )

    def test_local_worktree_redirect_blocks_child(self):
        subprocess.run(
            ["git", "config", "--local", "core.worktree", self.owner],
            cwd=self.other, env=self.env, check=True,
        )
        self.assert_blocked(self.launch(self.other), "must be inside the same Git checkout")

    def test_verification_rejects_git_redirect_before_clone_or_refresh(self):
        destination = self.scratch / "evidence"
        result = subprocess.run(
            [sys.executable, ROOT / "verify_prototype.py", "unused", destination],
            cwd=self.owner, capture_output=True, text=True,
            env={**self.env, "GIT_DIR": str(self.other / ".git"), "GIT_WORK_TREE": str(self.other)},
        )
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertIn("Verification cannot use inherited Git overrides", result.stderr)
        self.assertFalse((destination / "checkout").exists())
        labels = [json.loads(row)["label"] for row in (destination / "commands.jsonl").read_text().splitlines()]
        self.assertEqual(labels, ["git-environment"])


if __name__ == "__main__":
    unittest.main(verbosity=2)
