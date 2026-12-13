"""Offline tests. Synthetic manifests never edit generated upstream hashes."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import lifecycle as life

ROOT = life.f.ROOT.parents[1]
CLI = ROOT / "scripts/speckit"


class Base(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.targets = life.configured(life.config(ROOT)[0])

    def run_cli(self, *args, cwd=ROOT, **env):
        return subprocess.run([CLI, *args], cwd=cwd, capture_output=True, text=True,
                              env=dict(os.environ, **env))


class Lifecycle(Base):
    def discovery_case(self, tag, sha, decision, *, annotated=False):
        release = life.f.Release("https://github.com/github/spec-kit.git", "v2.9.0", "b"*40)
        before = life.config(ROOT)
        metadata = dict(tag_name=tag, draft=False, prerelease=False,
                        html_url=release.repository[:-4] + "/releases/tag/" + tag)
        ref = "refs/tags/" + tag
        refs = sha + "\t" + ref
        if annotated:
            refs = "c"*40 + "\t" + ref + "\n" + refs + "^{}"
        with patch.object(life.f, "latest_stable", return_value=metadata), patch.object(
                life, "git", return_value=refs), patch.object(life, "execute") as execute:
            result = life.discovery(ROOT, release)
            self.assertEqual(result, dict(tag=tag, revision=sha, decision=decision, newer=decision == "newer"))
            execute.assert_not_called()
        self.assertEqual(before, life.config(ROOT))

    def test_discovery(self):
        self.discovery_case("v2.9.0", "b"*40, "matching")

    def test_changed_identity(self):
        self.discovery_case("v2.9.0", "a"*40, "integrity-conflict", annotated=True)
        release = life.config(ROOT)[2]
        before = life.config(ROOT)
        data = dict(tag_name=release.tag, draft=False, prerelease=False,
                    html_url=release.repository[:-4] + "/releases/tag/" + release.tag)
        with patch.object(life, "identity"), patch.object(life, "git", side_effect=[
                str(ROOT), "0"*40+"\trefs/tags/"+release.tag]), patch.object(
                life.f, "latest_stable", return_value=data), patch("sys.argv", ["speckit", "check-updates"]), patch(
                "builtins.print") as output:
            self.assertEqual(life.main(ROOT), 1)
            self.assertEqual(json.loads(output.call_args.args[0])["latest"]["decision"], "integrity-conflict")
        self.assertEqual(before, life.config(ROOT))

    def test_newer(self):
        self.discovery_case("v2.10.0", "a"*40, "newer", annotated=True)

    def test_older(self):
        self.discovery_case("v2.8.0", "a"*40, "older")

    def test_unavailable_or_malformed(self):
        release = life.config(ROOT)[2]
        before = life.config(ROOT)
        data = dict(tag_name=release.tag, draft=False, prerelease=False,
                    html_url=release.repository[:-4] + "/releases/tag/" + release.tag)
        for metadata, refs in [(OSError(), ""), ({}, ""), (data, OSError()), (data, "bad")]:
            with patch.object(life.f, "latest_stable", side_effect=[metadata]), patch.object(
                    life, "git", side_effect=[refs]) as git, self.assertRaisesRegex(ValueError, "unavailable"):
                life.discovery(ROOT, release)
            if metadata is not data:
                git.assert_not_called()
            self.assertEqual(before, life.config(ROOT))

    def test_integration_configuration(self):
        from specify_cli.integrations import get_integration

        key = self.targets.default
        for enabled, default in (([], key), ([key, key], key), ([key], "missing"),
                                 (["unknown"], "unknown"), (["none"], "none"), (key, key)):
            with self.subTest(enabled=enabled), self.assertRaises(ValueError):
                life.integrations(enabled, default)
        agent = get_integration(key)
        with patch.object(agent, "multi_install_safe", False), self.assertRaises(ValueError):
            life.integrations([key], key)
        with patch.object(agent, "skills_dest", return_value=Path("../skills")), self.assertRaises(ValueError):
            life.integrations([key], key)

    def test_checkout_boundaries(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        for kwargs in (dict(cwd=self.root), dict(GIT_DIR=str(self.root / ".git"))):
            result = self.run_cli("install", **kwargs)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(json.loads(result.stdout)["ok"])
        folder = self.targets.skills[self.targets.default].parent
        (self.root / folder).symlink_to(ROOT / folder)
        with self.assertRaisesRegex(ValueError, "Unsafe"):
            life.managed(self.root, self.targets)

    def test_runtime_required_without_provisioning(self):
        with patch.object(life, "identity"), patch.object(life, "git", return_value=str(self.root)), \
                patch.object(life, "config", return_value=life.config(ROOT)), \
                patch.object(life.os, "execve") as start, patch("builtins.print") as out:
            for args in (["status"], ["verify"], ["install", "--dry-run"], ["install"]):
                with patch("sys.argv", ["speckit", *args]):
                    self.assertEqual(life.main(self.root), 1)
                    self.assertIn("runtime sync", json.loads(out.call_args.args[0])["error"])
            start.assert_not_called()
            self.assertFalse(list(self.root.iterdir()))

    def test_wrong_installed_revision(self):
        project, lock, release = life.config(ROOT)
        with patch("foundation.distribution") as dist:
            dist.return_value.version = release.cli_version
            dist.return_value.read_text.return_value = json.dumps(dict(
                url=release.repository, vcs_info=dict(vcs="git", commit_id="0"*40)))
            with self.assertRaisesRegex(ValueError, "Git revision"):
                life.f.validate_runtime(project, lock, release)

    def test_only_timestamp_is_ignored(self):
        name = ".specify/integrations/codex.manifest.json"
        data = b'{"installed_at": "2026-01-02T01:02:03+00:00", "files": {}}'
        clean = life.portable(name, data)
        self.assertEqual(clean, life.portable(name, data.replace(b"2026", b"2027")))
        self.assertNotEqual(clean, life.portable(name, data.replace(b"files", b"other")))
        for invalid in (data + data, data.replace(b"+00", b"+03"), data.replace(b"2026", b"wrong")):
            with self.assertRaises(ValueError):
                life.portable(name, invalid)

    def test_unexpected_product_change_fails_install(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        protected = self.root / "product.txt"
        protected.write_text("local content")
        copy = shutil.copy

        def render(stage, source, targets):
            (stage / ".specify").mkdir()
            (stage / ".specify/integration.json").write_text("{}")

        def unexpected_write(source, target):
            protected.write_text("changed")
            return copy(source, target)

        with patch.object(life, "render", render), patch.object(life, "verify", return_value=[]), \
                patch.object(shutil, "copy", unexpected_write):
            with self.assertRaisesRegex(ValueError, "Protected paths changed.*product.txt"):
                life.install(self.root, {}, None, self.targets, False, {})

    def test_failed_native_command_stops_before_writes(self):
        with patch.object(life, "execute", side_effect=["", ValueError("native failure")]) as run:
            with self.assertRaisesRegex(ValueError, "native failure"):
                life.install(self.root, {}, None, self.targets, False, {})
            self.assertEqual(run.call_count, 2)
        self.assertFalse(list(self.root.iterdir()))


class Native(Base):
    def setUp(self):
        super().setUp()
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        shutil.copytree(ROOT / life.SOURCE, self.root / life.SOURCE)
        self.release = life.config(ROOT)[2]
        self.manifest = life.f.preset_manifest(self.root / life.SOURCE, self.release)
        self.pointer = self.root / ".specify/feature.json"
        self.pointer.parent.mkdir()
        self.pointer.write_text('{"feature_directory":"specs/009-old"}')
        for name in ("specs/009-old/development-baseline.json", ".specify/memory/constitution.md",
                     ".agent/policies/git.md", "agent-orchestration/src/file.ts", "web/src/file.ts",
                     ".cursor/skills/custom/SKILL.md"):
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("local content")

    def install(self, dry=False):
        report = {}
        life.install(self.root, self.manifest, self.release, self.targets, dry, report)
        return report

    def snapshot(self):
        return {p: (p.stat().st_mtime_ns, p.stat().st_mode, p.read_bytes())
                for p in self.root.rglob("*") if p.is_file()}

    def test_native_lifecycle(self):
        before = self.snapshot()
        preview = self.install(True)
        self.assertEqual(before, self.snapshot())
        report = self.install()
        self.assertEqual(report["changes"], preview["changes"])
        self.assertEqual(len(report["checked"]), 6 * len(self.targets.skills) + 3)
        installed = self.snapshot()
        self.assertEqual(before, {p: installed[p] for p in before})
        for _ in range(2):
            self.assertEqual(life.verify(self.root, self.manifest, self.release, self.targets), report["checked"])
        with patch.object(life, "render", side_effect=AssertionError("unexpected reinstall")):
            self.assertEqual(self.install()["changes"], [])
        self.assertEqual(installed, self.snapshot())
        for path in (self.root / ".specify/presets/lewo/templates/tasks-template.md",
                     self.root / ".specify/integration.json"):
            path.write_bytes(path.read_bytes().replace(b'"integration_state_schema": 1', b'"integration_state_schema": 2') + b" ")
            with self.assertRaises(ValueError):
                life.verify(self.root, self.manifest, self.release, self.targets)
            path.write_bytes(installed[path][2])
        self.selection()
        skill = self.root / self.targets.skills[self.targets.default] / "speckit-implement/SKILL.md"
        skill.write_text("unexpected")
        drifted = self.snapshot()
        with self.assertRaisesRegex(ValueError, "drift"):
            self.install()
        self.assertEqual(self.snapshot(), drifted)
        skill.write_bytes(installed[skill][2])
        manifest = self.root / f".specify/integrations/{self.targets.default}.manifest.json"
        manifest.unlink()
        with self.assertRaises(FileNotFoundError):
            life.verify(self.root, self.manifest, self.release, self.targets)

    def test_reviewed_refresh_and_inventory(self):
        def checkpoint():
            life.git(self.root, "add", ".")
            life.git(self.root, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                     "-c", "core.hooksPath=/dev/null", "commit", "--no-gpg-sign", "-qm",
                     "test(speckit): record disposable installation")

        def sync():
            before = self.snapshot()
            plan = self.install(True)
            self.assertEqual(before, self.snapshot())
            actual = self.install()
            for key in ("changes", "removals"):
                self.assertEqual(plan[key], actual[key])
            self.assertEqual(self.install()["changes"], [])
            return actual

        self.install()
        checkpoint()
        template = self.root / life.SOURCE / "templates/spec-template.md"
        template.write_bytes(template.read_bytes() + b"\n<!-- fixture -->\n")
        (self.root / ".specify/integration.json").touch()  # Trigger a potential Git index refresh.
        installed = self.root / ".specify/presets/lewo/templates/spec-template.md"
        self.assertIn(str(installed.relative_to(self.root)), sync()["changes"])
        self.assertEqual(template.read_bytes(), installed.read_bytes())

        original = self.targets
        if len(original.skills) > 1:
            checkpoint()
            removed = original.default
            folder = self.root / original.skills[removed]
            custom = folder / "speckit-personal/SKILL.md"
            custom.parent.mkdir()
            custom.write_text("mine")
            extra = folder / "speckit-plan/notes.md"
            extra.write_text("notes")
            kept = [k for k in original.skills if k != removed]
            self.targets = life.integrations(kept, kept[0])
            manifest = f".specify/integrations/{removed}.manifest.json"
            expected = set(life.read(self.root / manifest)["files"]) | {manifest}
            self.assertEqual(set(sync()["removals"]), expected)
            self.assertFalse(any((self.root / p).exists() for p in expected))
            self.assertEqual(custom.read_text(), "mine")
            self.assertEqual(extra.read_text(), "notes")
            checkpoint()
            self.targets = original
            self.assertEqual(sync()["added"], [removed])
        self.assertEqual(self.pointer.read_text(), '{"feature_directory":"specs/009-old"}')

    def selection(self):
        env = dict(PATH=os.environ["PATH"], SPECIFY_FEATURE_NO_PERSIST="1",
                   SPECKIT_PYTHON_EXECUTABLE=life.sys.executable)

        def run(name, *args):
            return json.loads(subprocess.check_output(
                [self.root / ".specify/scripts/bash" / (name + ".sh"), "--json", *args],
                env=env, cwd=self.root, timeout=15))

        for expected in ("010", "011"):
            feature = run("create-new-feature", "--number", "9", "Separate feature")
            self.assertEqual(feature["FEATURE_NUM"], expected)
            folder = Path(feature["SPEC_FILE"]).parent
            env["SPECIFY_FEATURE_DIRECTORY"] = str(folder.relative_to(self.root))
            self.assertEqual(run("check-prerequisites", "--paths-only")["FEATURE_DIR"], str(folder))
            self.assertEqual(run("setup-plan")["IMPL_PLAN"], str(folder / "plan.md"))
            self.assertTrue(run("setup-tasks")["TASKS_TEMPLATE_CONTENT"])
            (folder / "tasks.md").write_text("# Synthetic tasks")
            self.assertEqual(run("check-prerequisites", "--require-spec", "--require-tasks",
                                 "--include-tasks")["FEATURE_DIR"], str(folder))
        self.assertEqual(self.pointer.read_text(), '{"feature_directory":"specs/009-old"}')
