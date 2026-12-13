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

    def run_cli(self, *args, cwd=ROOT, **env):
        return subprocess.run([CLI, *args], cwd=cwd, capture_output=True, text=True,
                              env=dict(os.environ, **env))


class Lifecycle(Base):
    def test_missing_runtime_status_and_preview_spies(self):
        self.fixture()
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        with patch.object(life, "identity", return_value="a"*40), patch.object(
                life, "git", return_value=str(self.root)), patch.object(
                life, "execute") as execute, patch.object(life, "discovery") as discover, patch.object(
                life.subprocess, "run") as run, patch("builtins.print") as output:
            for args in [["status"], ["install", "--dry-run"], ["reconcile", "--dry-run"]]:
                with patch("sys.argv", ["speckit", *args]):
                    life.main(self.root)
                data = json.loads(output.call_args.args[0])
                self.assertEqual(data["runtime"]["status"], "not provisioned")
                self.assertFalse(data["activation"])
            execute.assert_not_called()
            discover.assert_not_called()
            run.assert_not_called()
            self.assertFalse((self.root / life.TOOLS / ".venv").exists())

    def test_absent_environment_no_install_or_child(self):
        with patch.object(life.subprocess, "run") as run:
            self.assertEqual(life.runtime(self.root)["status"], "not provisioned")
            run.assert_not_called()
        self.assertFalse(list(self.root.iterdir()))
        runtime = self.root / "runtime"
        shutil.copy(ROOT / life.TOOLS / "runtime", runtime)
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        result = subprocess.run([runtime, "with", "touch", "child"], cwd=self.root, capture_output=True)
        self.assertIn(b"missing or invalid", result.stderr)
        self.assertFalse((self.root / "child").exists())

    def test_overrides_cross_checkout_and_claims(self):
        subprocess.run(["git", "init", "-q"], cwd=self.root, check=True)
        for kwargs in (dict(cwd=self.root), dict(GIT_DIR=str(self.root / ".git"))):
            result = self.run_cli("install", "--experiment", **kwargs)
            self.assertNotIn("target", json.loads(result.stdout))
            self.assertNotEqual(result.returncode, 0)
        for args in [("install",), ("reconcile",), ("upgrade", "--dry-run"), ("rollback",),
                     ("install", "--experiment", str(self.root))]:
            result = self.run_cli(*args, DISPOSABLE="1")
            self.assertEqual(result.returncode, 2)
            self.assertFalse(result.stdout)

    def discovery_case(self, tag, sha, decision, *, annotated=False):
        release = life.f.Release("https://github.com/github/spec-kit.git", "v2.9.0", "b"*40)
        before = life.inventory(ROOT, life.CONFIG)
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
        self.assertEqual(before, life.inventory(ROOT, life.CONFIG))

    def test_discovery(self):
        self.discovery_case("v2.9.0", "b"*40, "matching")

    def test_changed_identity(self):
        self.discovery_case("v2.9.0", "a"*40, "integrity-conflict", annotated=True)
        release = life.config(ROOT)[2]
        before = life.inventory(ROOT, life.CONFIG)
        data = dict(tag_name=release.tag, draft=False, prerelease=False,
                    html_url=release.repository[:-4] + "/releases/tag/" + release.tag)
        with patch.object(life, "identity"), patch.object(life, "status", return_value={
                "artifacts": {"state": "legacy"}}), patch.object(life, "git", side_effect=[
                str(ROOT), "0"*40+"\trefs/tags/"+release.tag]), patch.object(
                life.f, "latest_stable", return_value=data), patch("sys.argv", ["speckit", "check-updates"]), patch(
                "builtins.print") as output:
            self.assertEqual(life.main(ROOT), 1)
            self.assertEqual(json.loads(output.call_args.args[0])["latest"]["decision"], "integrity-conflict")
        self.assertEqual(before, life.inventory(ROOT, life.CONFIG))

    def test_newer(self):
        self.discovery_case("v2.10.0", "a"*40, "newer", annotated=True)

    def test_older(self):
        self.discovery_case("v2.8.0", "a"*40, "older")

    def test_unavailable_or_malformed(self):
        release = life.config(ROOT)[2]
        before = life.inventory(ROOT, life.CONFIG)
        data = dict(tag_name=release.tag, draft=False, prerelease=False,
                    html_url=release.repository[:-4] + "/releases/tag/" + release.tag)
        for metadata, refs in [(OSError(), ""), ({}, ""), (data, OSError()), (data, "bad")]:
            with patch.object(life.f, "latest_stable", side_effect=[metadata]), patch.object(
                    life, "git", side_effect=[refs]) as git, self.assertRaisesRegex(ValueError, "unavailable"):
                life.discovery(ROOT, release)
            if metadata is not data:
                git.assert_not_called()
            self.assertEqual(before, life.inventory(ROOT, life.CONFIG))

    def fixture(self):
        for name in (".cursor/skills", ".specify/integrations", ".specify/templates", ".specify/memory",
                     life.SOURCE / "templates"):
            (self.root / name).mkdir(parents=True)
        for name in life.CONFIG + [life.TOOLS / "expected.json"]:
            shutil.copy(ROOT / name, self.root / name)
        (self.root / life.SOURCE / "preset.yml").write_text("fixture")
        spec = self.root / life.SPEC
        (spec / "integration.json").write_text(json.dumps(dict(version="fixture", default_integration="codex",
                                                               installed_integrations=["codex"])))
        (spec / "init-options.json").write_text("{}")
        (spec / "feature.json").write_text("{}")
        skill = self.root / life.f.SKILLS["codex"]
        skill.parent.mkdir(parents=True)
        skill.write_text("known")
        (spec / "integrations/codex.manifest.json").write_text(json.dumps(dict(
            version="fixture", installed_at="2025-01-01T00:00:00+00:00",
            files={str(life.f.SKILLS["codex"]): life.f.sha256(skill)})))

    def test_unknown_inputs_never_force(self):
        self.fixture()
        skill = self.root / life.f.SKILLS["codex"]
        manifest = self.root / ".specify/integrations/codex.manifest.json"
        registry = self.root / ".specify/integration.json"
        original = manifest.read_bytes()
        with patch.object(life, "destination"), patch.object(life, "execute") as run:
            def rejected():
                with self.assertRaises(ValueError):
                    life.transition(self.root, "fixture", [initial, "next"], life.REPAIR[:1], [], life.installation)
                run.assert_not_called()

            # Use a synthetic reviewed input for the force guard.
            initial = life.installation(self.root)
            skill.write_text("unknown")
            rejected()
            fake = life.read(manifest)
            fake["files"] = {str(life.f.SKILLS["codex"]): life.f.sha256(skill)}
            manifest.write_text(json.dumps(fake, indent=2))
            self.assertFalse(life.f.inspect_manifest(self.root, manifest)["drift"])
            rejected()
            fake["files"]["../escape"] = "a"*64
            manifest.write_text(json.dumps(fake, indent=2))
            rejected()
            manifest.write_text("{")
            rejected()
            manifest.unlink()
            rejected()
            manifest.write_bytes(original)
            skill.write_text("known")
            registry.write_text(registry.read_text() + " ")
            self.assertEqual(life.snapshot(self.root)["state"], "unexpected")
            rejected()
            registry.write_text(registry.read_text().rstrip())
            skill.unlink()
            skill.symlink_to(registry)
            rejected()

    def test_known_repair_then_noop(self):
        start = len(life.INSTALL)
        states = list(range(start + len(life.REPAIR) + 1))
        review = dict(origin="fixture", states=states)
        report = dict(artifacts=dict(state="authorized-drift"), reviewed=True, representative=False,
                      runtime=dict(preset_valid=True, effective="checked"))
        final = dict(report, representative=True)
        with patch.object(life, "status", side_effect=[report, final, final]), patch.object(
                life, "destination"), patch.object(life, "historical", side_effect=[
                    d for pair in zip(states[start:], states[start+1:]) for d in pair]), patch.object(
                life, "execute", side_effect=lambda root, args, log: log.append({})) as run:
            for _ in range(2):
                self.assertTrue(life.apply(ROOT, review, "reconcile", [])["representative"])
            self.assertEqual([call.args[1][1:] for call in run.call_args_list], life.REPAIR)

    def test_partial_failure_stops_sequence(self):
        self.fixture()
        def partial(*args, **kwargs):
            (self.root / ".specify/partial").write_text("incomplete")
            return subprocess.CompletedProcess(args, 1)
        with patch.object(life, "destination"), patch.object(
                life.subprocess, "run", side_effect=partial) as run:
            log = []
            with self.assertRaisesRegex(ValueError, "operation failed"):
                life.transition(self.root, "fixture", [life.installation(self.root), None, None],
                                life.INSTALL[:2], log, life.installation)
            self.assertEqual(log[0]["exit"], 1)
            run.assert_called_once()
            self.assertEqual(life.snapshot(self.root)["state"], "unexpected")
            self.assertEqual((self.root / ".specify/feature.json").read_bytes(),
                             b"{}")

    def test_feature_and_protected_separation(self):
        self.fixture()
        inputs = life.candidate(self.root)
        start = life.installation(self.root)
        for name in ("feature.json", "memory/constitution.md"):
            (self.root / life.SPEC / name).write_text("different")
            self.assertEqual(start, life.installation(self.root))
        self.assertEqual(inputs, life.candidate(self.root))

    def test_synthetic_contribution(self):
        self.fixture()
        reference = self.root / "reference"
        for folder in [life.SOURCE, ".agents", ".cursor", ".specify"]:
            shutil.copytree(self.root / folder, reference / folder)
        relative = Path("templates/synthetic.md")
        content = "fixture only"
        source = self.root / life.SOURCE / relative
        initial = life.candidate(self.root)
        source.write_text(content)
        self.assertNotEqual(initial, life.candidate(self.root))
        target = Path(".specify/templates") / relative.name
        expected = [life.installation(reference)]
        (reference / target).write_text(content)
        expected.append(life.installation(reference))

        def generate(root, argv, log):
            (root / target).write_bytes(source.read_bytes())
            log.append({})

        with patch.object(life, "destination"), patch.object(life, "execute", side_effect=generate):
            life.transition(self.root, "fixture", expected, [["fixture"]], [], life.installation)
        self.assertEqual((self.root / target).read_text(), content)


class History(Base):
    """Only tiny synthetic repositories and dummy manager files are committed."""
    def commit(self, message):
        life.git(self.root, "add", ".")
        life.git(self.root, "-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid",
                 "-c", "commit.gpgsign=false", "commit", "-m", f"test(history): {message}")
        return life.identity(self.root)

    def setUp(self):
        super().setUp()
        life.git(self.root, "init", "-q")
        for folder in [".agents", ".cursor", ".specify", "scripts", life.SOURCE, "specs"]:
            path = self.root / folder
            path.mkdir(parents=True)
            (path / "example").write_text("fixture")
        for path in life.CONFIG:
            (self.root / path).write_text("configuration")
        self.origin = self.commit("create baseline")
        for path in life.OVERLAY:
            (self.root / path).write_text("synthetic tooling")
        receipt = self.root / life.TOOLS / "experiment.json"
        receipt.write_text(json.dumps(dict(origin=self.origin, states=[life.historical(self.root)])))
        (self.root / life.TOOLS / "expected.json").write_text(json.dumps(dict(
            historical_receipt=life.f.sha256(receipt), candidate=life.candidate(self.root))))

    def test_before_acceptance_and_descendants(self):
        for step in ("uncommitted", "accepted", "descendant"):
            if step == "descendant":
                (self.root / "other").write_text("unrelated")
            if step != "uncommitted":
                self.commit("simulate " + step)
            result = {}
            root, _ = life.prepare(self.root, result)
            self.addCleanup(shutil.rmtree, root.parent)
            self.assertEqual(life.identity(root), self.origin)
            self.assertEqual(result["caller"], life.identity(self.root))
            self.assertFalse((root / "other").exists())

    def test_unrelated_history_and_changed_inputs(self):
        for path in [life.SOURCE / "example", *life.CONFIG]:
            with patch.object(life.tempfile, "mkdtemp") as allocate, patch.object(life, "execute") as run:
                saved = (self.root / path).read_bytes()
                (self.root / path).write_text("altered")
                with self.assertRaisesRegex(ValueError, "candidate"):
                    life.experiment(self.root, {})
                (self.root / path).write_bytes(saved)
                allocate.assert_not_called()
                run.assert_not_called()
        with patch.object(life.tempfile, "mkdtemp") as allocate, patch.object(life, "execute") as run:
            life.git(self.root, "checkout", "--orphan", "independent")
            self.commit("create unrelated root")
            with self.assertRaises(subprocess.CalledProcessError):
                life.experiment(self.root, {})
            allocate.assert_not_called()
            run.assert_not_called()

    def test_unexpected_clone(self):
        git = life.git
        def inject(root, *args):
            result = git(root, *args)
            if args[0] == "clone":
                (Path(args[-1]) / "unexpected").write_text("keep")
            self.assertNotEqual(args[0], "switch")
            return result
        result = {}
        with patch.object(life, "git", side_effect=inject), patch.object(life, "execute") as run:
            with self.assertRaisesRegex(ValueError, "destination"):
                life.experiment(self.root, result)
            run.assert_not_called()
        root = Path(result["target"])
        self.addCleanup(shutil.rmtree, root.parent)
        self.assertEqual((root / "unexpected").read_text(), "keep")

    def test_protected_changes_block_force(self):
        (self.root / ".git/info/exclude").write_text("specs/ignored\n")
        for name in ("example", "new", "ignored"):
            path = self.root / "specs" / name
            path.write_text("changed")
            with patch.object(life, "execute") as run:
                with self.assertRaisesRegex(ValueError, "Protected"):
                    life.transition(self.root, self.origin, [1, 2], life.REPAIR[:1], [], lambda _: 1)
                run.assert_not_called()
            if name == "example":
                path.write_text("fixture")
            else:
                path.unlink()


@unittest.skipUnless(os.getenv("SK_RUNTIME_TESTS") == "1", "explicit locked runtime checks")
class RuntimeIntegration(Base):
    def test_synthetic_preset_manifest(self):
        import yaml
        source = self.root / "preset"
        shutil.copytree(ROOT / life.SOURCE, source)
        document = yaml.safe_load((source / "preset.yml").read_text())
        path = "templates/synthetic.md"
        (source / path).write_text("fixture only")
        document["provides"]["templates"].append(dict(type="template", name="synthetic",
                                                     file=path, strategy="replace"))
        (source / "preset.yml").write_text(yaml.safe_dump(document))
        release = life.config(ROOT)[2]
        with self.assertRaises(ValueError):
            life.f.preset_manifest(source, release)
        with patch.dict(life.f.CONTRIBUTIONS, {("template", "synthetic"): path}):
            self.assertEqual(life.f.preset_manifest(source, release), document)

    def test_fresh_shell_children(self):
        for name in ("codex", "cursor-agent"):
            child = self.root / name
            child.write_text('#!/bin/sh\nexec "$SPECKIT_PYTHON_EXECUTABLE" -I -B -c "import sys,yaml; print(sys.executable)"\n')
            child.chmod(0o700)
            result = subprocess.check_output(
                ["bash", "--noprofile", "--norc", "tooling/speckit/runtime", "with", child],
                cwd=ROOT, env={"PATH": os.environ["PATH"], "PYTHONDONTWRITEBYTECODE": "1"}, text=True)
            self.assertEqual(result.strip(), str(ROOT / life.TOOLS / ".venv/bin/python"))


@unittest.skipUnless(os.getenv("SK_HISTORY_TESTS") == "1", "explicit historical integration")
class HistoricalIntegration(Base):
    def setUp(self):
        super().setUp()
        # Exercise the historical manager with its immutable tasks-only inputs.
        self.historical = self.root / "historical"
        life.git(ROOT, "clone", "--no-local", "--no-checkout", str(ROOT), str(self.historical))
        baseline = "c982c145692b4675a29764105d5add426f0981b7"
        life.git(self.historical, "switch", "--detach", baseline)
        life.destination(self.historical, baseline)

    def historical_cli(self, *args):
        return subprocess.run([self.historical / "scripts/speckit", *args, "--json"],
                              cwd=self.historical, capture_output=True, text=True)

    def test_status_and_previews(self):
        life.execute(self.historical, ["sync"], [])
        before = life.inventory_bytes(self.historical)
        for args in [("status",), ("install", "--dry-run"), ("reconcile", "--dry-run")]:
            result = self.historical_cli(*args)
            self.assertEqual(result.returncode, 3 if args[0] == "status" else 0, result.stderr)
            data = json.loads(result.stdout)
            self.assertFalse(data["activation"])
            self.assertEqual(data["acceptance"], "proposed")
            self.assertEqual(data["artifacts"]["state"], "legacy")
            self.assertEqual(set(data["artifacts"]["missing"]), life.HISTORICAL)
            self.assertEqual(data["runtime"]["status"], "provisioned")
            self.assertEqual(life.inventory_bytes(self.historical), before)

    def test_experiment(self):
        result = self.historical_cli("install", "--experiment")
        self.assertEqual(result.returncode, 0, result.stderr)
        data = json.loads(result.stdout)
        self.assertTrue(data["verified"])
        self.assertEqual(data["repeat_forces"], 0)
        self.assertEqual([op["after"] for op in data["operations"] if "after" in op],
                         life.receipt(ROOT)["states"][1:])
        # Keep exact tasks-only rendering evidence separate from the evolving candidate.
        for agent, digest in {
            "codex": "ba3f1bf0cea84fb3769c9d4aeac524b3c6720b5a863446edf8fa341efca80ce6",
            "cursor-agent": "e6c2d9bfdf36ca42e7ba517a1be1578d4808df3a1e04b234f6302426579d1d4a",
        }.items():
            self.assertEqual(life.f.sha256(Path(data["target"]) / life.f.SKILLS[agent]), digest)
        print(result.stdout.strip())


if __name__ == "__main__":
    unittest.main()
