"""Prospective preset checks independent of the historical candidate profile."""
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

import yaml

import lifecycle as life


ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "tooling/speckit/lewo-preset"
COMMANDS = {"specify", "clarify", "plan", "tasks", "analyze", "implement"}
TEMPLATES = {"spec-template", "plan-template", "tasks-template"}
GATE = "./scripts/speckit-check-plan <repository-relative-tasks-file> --json"


def command(name):
    return (SOURCE / f"commands/speckit.{name}.md").read_text()


class Authoring(unittest.TestCase):
    def test_replacements(self):
        entries = yaml.safe_load((SOURCE / "preset.yml").read_text())["provides"]["templates"]
        expected = {("command", "speckit." + n) for n in COMMANDS}
        expected.update(("template", n) for n in TEMPLATES)
        self.assertCountEqual([(e["type"], e["name"]) for e in entries], expected)
        for e in entries:
            self.assertEqual(e["strategy"], "replace")
            self.assertEqual(e["file"], f"{e['type']}s/{e['name']}.md")
            self.assertTrue((SOURCE / e["file"]).is_file())

    def test_tasks_preflight(self):
        preflight = command("tasks").split("## Read-only preflight", 1)[1].split("## Before authoring", 1)[0]
        rule = preflight.split("\n4. ", 1)[1].split("\n5. ", 1)[0]
        for term in ("Before any hooks or artifact writes", "If status is unknown, stop",
                     "only with explicit authorization and only while the plan is mutable and unaccepted",
                     "Never rewrite or extend historical, accepted, frozen, bound or active plans",
                     "new independent follow-up feature", "System-owned completion tracking is outside Tasks authority"):
            self.assertIn(term, rule)
        self.assertNotIn("require existing revision authorization", rule)

    def test_gate_instructions(self):
        for name in ("tasks", "analyze"):
            body = " ".join(command(name).split())
            for term in (GATE, "exit 0", "exactly one valid JSON object", "PASS",
                         "lewo/speckit-compatibility/v1", "working-tree",
                         "verification-authority/ordinary-checks-v1", "matching locator",
                         "sha256:", "exact file bytes", "input, coverage, parser, admission",
                         "structure each `passed`", "malformed", "stale", "fresh verification",
                         "Never run declared validation", "Never bind or launch"):
                self.assertIn(term, body, (name, term))
        self.assertIn("Correct only the mutable plan", command("tasks"))
        self.assertNotIn("send: true", command("tasks"))
        self.assertIn("Never repair the plan", command("analyze"))
        self.assertIn("blocks successful handoff", command("analyze"))

    def test_single_task_instructions(self):
        body = " ".join(command("implement").split())
        for term in ("RunTask", "one assigned taskKey", "trusted frozen definition",
                     "without edits or hook dispatch", "Never launch another agent",
                     "Never edit task definitions", "regression evidence", "TypeSpec",
                     "mandatory drift verification", "exact affected paths", "risk-based",
                     "hooks.before_implement", "hooks.after_implement", "EXECUTE_COMMAND:",
                     "Unknown mandatory hook status blocks", "executor-agent-outcome/2",
                     "Stop after this task", "advance the supervisor", "CommitTask"):
            self.assertIn(term, body, term)

    def test_new_plan(self):
        with tempfile.TemporaryDirectory(dir=ROOT) as tmp:
            path = Path(tmp) / "tasks.md"
            locator = str(path.relative_to(ROOT))
            row = "## Phase 1: Demo\n- [ ] T001 Fix it (depends: none)"
            def check(text, code):
                data = (text + "\n").encode()
                path.write_bytes(data)
                result = subprocess.run(["./scripts/speckit-check-plan", locator, "--json"],
                                        cwd=ROOT, capture_output=True)
                self.assertEqual(result.returncode, code, result.stdout + result.stderr)
                report = json.loads(result.stdout)
                self.assertEqual(report["locator"], locator)
                self.assertEqual(report["sha256"], "sha256:" + hashlib.sha256(data).hexdigest())
                self.assertIs(report["executionAuthorized"], False)
                self.assertEqual(path.read_bytes(), data)
                return report

            bad = check(row, 1)
            self.assertEqual(bad["status"], "FAIL")
            self.assertIn("missing_validation", {d["code"] for d in bad["diagnostics"]})
            vague = check(row + " (validation: web-typecheck)", 0)
            self.assertEqual(vague["status"], "PASS")
            self.assertIs(vague["semanticCompletenessEstablished"], False)
            fixed = check(row.replace("Fix it", "Show No results in web/src/Results.tsx for zero matches")
                          + " (validation: web-typecheck)", 0)
            self.assertEqual(fixed["status"], "PASS")
            self.assertNotEqual(fixed["sha256"], vague["sha256"])
            self.assertEqual(fixed["layers"], dict.fromkeys(
                ("input", "coverage", "parser", "admission", "structure"), "passed"))

    @unittest.skipUnless(os.getenv("SK_RENDERED_ROOT"), "requires disposable native installation")
    def test_native_outputs(self):
        root = Path(os.environ["SK_RENDERED_ROOT"]).resolve()
        installed = root / ".specify/presets/lewo"
        for path in SOURCE.rglob("*"):
            if path.is_file():
                self.assertEqual((installed / path.relative_to(SOURCE)).read_bytes(), path.read_bytes())
        for folder in life.configured(life.config(root)[0]).skills.values():
            for name in COMMANDS:
                text = (root / folder / f"speckit-{name}/SKILL.md").read_text()
                self.assertIn("source: preset:lewo", text)
                if name == "tasks":
                    rule = command(name).split("\n4. ", 1)[1].split("\n5. ", 1)[0]
                    self.assertIn(rule, text.split("hooks.before_tasks", 1)[0])
                if name == "implement":
                    self.assertTrue(text.strip().endswith(command(name).split("---", 2)[2].strip()))
                if name in ("tasks", "analyze"):
                    self.assertIn(GATE, text)
        for name in TEMPLATES:
            result = subprocess.check_output(["./tooling/speckit/runtime", "with",
                ".specify/scripts/bash/resolve-template.sh", name, "--json"], cwd=root)
            self.assertEqual(json.loads(result)["TEMPLATE_CONTENT"].encode(),
                             (SOURCE / f"templates/{name}.md").read_bytes())


if __name__ == "__main__":
    unittest.main()
