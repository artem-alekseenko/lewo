"""LEWO authoring contracts, rendered commands and Bash setup."""
from datetime import date
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import yaml
from specify_cli._invocation_style import get_invocation_prefix
from specify_cli.integrations import get_integration

import foundation as f
import lifecycle as life


OWNER = f.ROOT.parents[1]


class Specify(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name).resolve()
        self.source = self.root / life.SOURCE
        shutil.copytree(OWNER / life.SOURCE, self.source)
        self.release = life.config(OWNER)[2]
        self.manifest = f.preset_manifest(self.source, self.release)

    def test_missing_or_redirected(self):
        for relative in f.contributions(self.manifest).values():
            path = self.source / relative
            other = self.root / path.name
            path.rename(other)
            with self.assertRaises(ValueError):
                f.preset_manifest(self.source, self.release)
            path.symlink_to(other)
            with self.assertRaises(ValueError):
                f.preset_manifest(self.source, self.release)
            path.unlink()
            other.rename(path)

    def test_contribution_declarations(self):
        manifest = self.source / "preset.yml"
        original = manifest.read_text()
        for _, command in f.contributions(self.manifest):
            self.check_declarations(manifest, original, command)

    def check_declarations(self, manifest, original, command):
        for change in ("duplicate", "missing", "unexpected", "escape", "strategy"):
            data = yaml.safe_load(original)
            entries = data["provides"]["templates"]
            entry = next(item for item in entries if item["name"] == command)
            if change == "duplicate":
                entries.append(entry)
            elif change == "missing":
                entries.remove(entry)
            elif change == "strategy":
                entry["strategy"] = "append"
            else:
                entry["file"] = "../outside" if change == "escape" else "commands/other.md"
            manifest.write_text(yaml.safe_dump(data))
            with self.subTest(change=change), self.assertRaises(ValueError):
                f.preset_manifest(self.source, self.release)

    def test_template(self):
        self.check_template("spec-template")

    def test_plan_resolution(self):
        self.check_template("plan-template")

    def check_template(self, name):
        path = f".specify/presets/lewo/templates/{name}.md"
        active = dict(active=True, presetId="lewo", strategy="replace", sourcePath=path)
        installed = self.root / path
        installed.parent.mkdir(parents=True)
        canonical = (self.source / "templates" / (name + ".md")).read_text()
        payload = dict(TEMPLATE_NAME=name, TEMPLATE_CONTENT=canonical)

        def check():
            f.compare_resolution(self.root, self.source, name, dict(stack=[active]), payload)

        with self.assertRaises(FileNotFoundError):
            check()
        installed.write_text(canonical)
        check()
        with patch.dict(active, presetId=None), self.assertRaises(ValueError):
            check()
        with patch.dict(payload, TEMPLATE_CONTENT="upstream"), self.assertRaises(ValueError):
            check()
        installed.write_text("changed")
        with self.assertRaises(ValueError):
            check()

    @unittest.skipUnless(os.getenv("SK_RENDERED_ROOT"), "requires native installation")
    def test_native_setup(self):
        self.check_plan_setup(Path(os.environ["SK_RENDERED_ROOT"]).resolve())

    def check_plan_setup(self, checkout):
        # Exercise the installed Bash stack on synthetic files only.
        folder = self.root / ".specify"
        for name in ("scripts", "presets", "templates"):
            shutil.copytree(checkout / ".specify" / name, folder / name)
        feature = self.root / "specs/fixture"
        feature.mkdir(parents=True)
        pointer = folder / "feature.json"
        pointer.write_text('{"feature_directory":"specs/other"}')
        spec = feature / "spec.md"
        plan = feature / "plan.md"
        env = dict(PATH=os.environ["PATH"], SPECIFY_FEATURE_NO_PERSIST="1",
                   SPECIFY_FEATURE_DIRECTORY="specs/fixture",
                   SPECKIT_PYTHON_EXECUTABLE=str(checkout / life.TOOLS / ".venv/bin/python"))

        def run(script, *args):
            return json.loads(subprocess.check_output(
                ["bash", folder / "scripts/bash" / script, "--json", *args], cwd=self.root, env=env))

        expected = dict(FEATURE_DIR=str(feature), FEATURE_SPEC=str(spec), IMPL_PLAN=str(plan), BRANCH="fixture")
        # Paths-only succeeds even with an absent or redirected spec. Illustrate
        # the prompt precondition with a spy, without running setup on either.
        with patch("subprocess.run", wraps=subprocess.run) as calls:
            for redirected in (False, True):
                if redirected:
                    spec.symlink_to(pointer)
                paths = run("check-prerequisites.sh", "--paths-only")
                self.assertEqual(paths, dict(expected, REPO_ROOT=str(self.root), TASKS=str(feature / "tasks.md")))
                selected = Path(paths["FEATURE_SPEC"])
                if selected.is_file() and not selected.is_symlink():
                    run("setup-plan.sh")
            self.assertFalse(any("setup-plan.sh" in str(call) for call in calls.call_args_list))
        self.assertFalse(plan.exists())
        spec.unlink()
        spec.write_text("# Synthetic feature")
        template = (self.source / "templates/plan-template.md").read_bytes()
        today = date.today()
        self.assertEqual(run("setup-plan.sh"), expected)
        self.assertIn(plan.read_bytes(), [template.replace(b"[DATE]", d.isoformat().encode())
                                         for d in (today, date.today())])
        plan.write_text("accepted")
        self.assertEqual(run("setup-plan.sh"), expected)
        tasks = feature / "tasks.md"
        content = (self.source / "templates/tasks-template.md").read_text()
        self.assertEqual(run("setup-tasks.sh")["TASKS_TEMPLATE_CONTENT"], content)
        self.assertFalse(tasks.exists())
        tasks.write_text("reviewed")
        self.assertEqual(run("setup-tasks.sh")["TASKS_TEMPLATE_CONTENT"], content)
        self.assertEqual(tasks.read_text(), "reviewed")
        self.assertEqual(plan.read_text(), "accepted")
        self.assertEqual(pointer.read_text(), '{"feature_directory":"specs/other"}')
        self.assertEqual(spec.read_text(), "# Synthetic feature")

    def test_rendered_commands(self):
        output = self.root / "synthetic.md"
        for name in ("analyze", "plan", "clarify", "tasks", "specify"):
            source = self.source / f"commands/speckit.{name}.md"
            _, header, body = source.read_text().split("---\n", 2)
            meta = yaml.safe_load(header)
            fields = dict(name="speckit-" + name, description=meta["description"],
                          compatibility="Requires spec-kit project structure with .specify/ directory",
                          metadata=dict(author="github-spec-kit", source="preset:lewo", version="0.1.0"))
            for agent in life.configured(life.config(OWNER)[0]).skills:
                prefix = get_invocation_prefix(agent, True)
                rendered = body.replace("{ARGS}", "$ARGUMENTS").replace("{SCRIPT}", ".specify/" + meta["scripts"]["sh"])
                rendered = rendered.replace("`/memory/", "`.specify/memory/")
                for target in ("SPECIFY", "PLAN", "TASKS", "CLARIFY"):
                    rendered = rendered.replace("__SPECKIT_COMMAND_" + target + "__",
                                                prefix + "speckit-" + target.lower())
                rendered = rendered.replace("- For each executable hook,",
                    "- When constructing command invocations from hook command names, replace dots "
                    "(`.`) with hyphens (`-`). For example, `speckit.git.commit` → `"
                    + prefix + "speckit-git-commit`.\n- For each executable hook,")
                text = "---\n" + yaml.safe_dump(fields, sort_keys=False) + "---\n\n# Speckit " + name.title() + " Skill\n" + rendered
                text = get_integration(agent).post_process_skill_content(text)
                output.write_text(text)
                f.compare_skill(self.source, output, agent, self.manifest, name)
                if name == "analyze":
                    self.assert_hooks(text, name)
                    for token in ("STRICTLY READ-ONLY", "$ARGUMENTS", prefix + "speckit-plan",
                                  "preset:lewo", "ADR alone grants no exception",
                                  ".specify/scripts/bash/check-prerequisites.sh --json --require-spec "
                                  "--require-tasks --include-tasks"):
                        self.assertIn(token, text)
                        output.write_text(text.replace(token, "broken"))
                        with self.assertRaises(ValueError):
                            f.compare_skill(self.source, output, agent, self.manifest, name)
                    output.write_text(text + "extra")
                    with self.assertRaises(ValueError):
                        f.compare_skill(self.source, output, agent, self.manifest, name)
                if name == "tasks":
                    self.assert_tasks_setup(text)
                if name in ("clarify", "plan"):
                    self.assert_hooks(text, name)
                    required = (("TypeSpec as the canonical source", "risk-based test strategy",
                                 ".specify/scripts/bash/setup-plan.sh --json", prefix + "speckit-tasks")
                                if name == "plan" else ("paid-operation attribution",
                                  ".specify/scripts/bash/check-prerequisites.sh --json --paths-only",
                                  prefix + "speckit-plan"))
                    for token in (*required, "$ARGUMENTS", "preset:lewo", prefix + "speckit-clarify"):
                        self.assertIn(token, text)
                        output.write_text(text.replace(token, ""))
                        with self.assertRaises(ValueError):
                            f.compare_skill(self.source, output, agent, self.manifest, name)
                    output.write_text(text + "extra")
                    with self.assertRaises(ValueError):
                        f.compare_skill(self.source, output, agent, self.manifest, name)
                if name == "specify":
                    self.assert_hooks(text)
                    for token in ("Paid operations", "$ARGUMENTS", "resolve-template.sh",
                                  "preset:lewo", prefix + "speckit-specify", "before_specify", "after_specify"):
                        self.assertIn(token, text)
                        output.write_text(text.replace(token, "broken"))
                        with self.assertRaises(ValueError):
                            f.compare_skill(self.source, output, agent, self.manifest, name)
                    output.write_text(text + "extra")
                    with self.assertRaises(ValueError):
                        f.compare_skill(self.source, output, agent, self.manifest, name)

    def assert_hooks(self, text, name="specify"):
        before, after = text.split("## Mandatory Post-Execution Hooks")
        for phase, block in (("before_" + name, before), ("after_" + name, after)):
            self.assertIn(f"report the read or parse error and that `{phase}` hooks were unchecked", block)
            self.assertIn("Mandatory hook status is unknown", block)
            self.assertIn("actually invoke the hook and wait", block)
            self.assertIn("leave condition evaluation to the HookExecutor", block)
        self.assertIn("authorization applies before dispatch in both hook phases", before)
        self.assertIn("lacks authorization, cannot run or fails, stop", before)
        self.assertIn("Optional suggestions require explicit opt-in", before)
        self.assertIn("Never create or switch branches, commit, push, publish", before)
        self.assertIn("Disclosure does not count as execution", after)
        target = ("task generation even with complete artifacts" if name == "plan"
                  else "planning even with a complete checklist")
        if name in ("tasks", "analyze"):
            target = "handoff even with complete artifacts"
        self.assertIn("Unknown mandatory hook status blocks successful completion and readiness for " + target, after)

    def test_tasks_resolution(self):
        self.check_template("tasks-template")

    def assert_tasks_setup(self, text):
        self.assertIn("TASKS_TEMPLATE_CONTENT to be a nonempty string matching the previously verified "
                      "TEMPLATE_CONTENT exactly", text)
        self.assertIn("If missing, empty, invalid or mismatched, stop before authoring", text)
        self.assertIn("Never use that file as a fallback", text)
        self.assertIn("Use only the verified TASKS_TEMPLATE_CONTENT", text)
        self.assertNotIn("read TASKS_TEMPLATE", text)
        self.assertNotIn("For older setup scripts", text)

    def test_atomic_contract_example(self):
        command = (self.source / "commands/speckit.tasks.md").read_text()
        for rule in ("canonical edit and all required tracked derivatives in one atomic task",
                     "File and line heuristics never justify splitting it",
                     "After every TypeSpec change require the authoritative regeneration and drift gate",
                     "Named checks alone cannot prove regeneration",
                     "both project policy and the authoritative generation contract explicitly permit it"):
            self.assertIn(rule, command)
        template = (self.source / "templates/tasks-template.md").read_text()
        rows = [line for line in template.splitlines() if line.startswith("- [ ] T")]
        self.assertEqual(len(rows), 9)
        for token in ("contracts/search.tsp", "regenerate web/src/generated/search.ts",
                      "passed and output_ref", "authoritative regeneration and drift gate",
                      "no repeat diff", "(validation: web-typecheck; web-test-unit)"):
            self.assertIn(token, rows[0])
        self.assertEqual(template.count("web/src/generated/search.ts"), 1)
        self.assertNotIn("temporary output", template)
        self.assertIn("compatibility fixtures", rows[1])
        self.assertIn("(depends: T001)", rows[1])
        for row, path in zip(rows[2:4], ("web/src/provider/search.ts", "web/src/Results.tsx")):
            self.assertIn(path, row)
            self.assertIn("(depends: T002)", row)
        self.assertIn("(depends: T003, T004)", rows[4])

    def test_tasks_policy(self):
        text = (self.source / "commands/speckit.tasks.md").read_text()
        self.assert_hooks(text, "tasks")
        self.assert_tasks_setup(text)
        self.assertLess(text.index("--paths-only"), text.index("hooks.before_tasks"))
        self.assertLess(text.index("Before any hooks or artifact writes"), text.index("{SCRIPT}"))
        for token in ("SPECIFY_FEATURE_NO_PERSIST=1", "TASKS_TEMPLATE_CONTENT", "symlink redirects",
                      "Never rewrite or extend historical, accepted, frozen, bound or active plans", "one selected product task", "1–3 checkable",
                      "1–6 files", "≤300", "~450 characters excluding", "do not use `(scope:",
                      "duplicate references", "never overrides prerequisites", "risk-based tests",
                      "before story acceptance", "pinned generation → compatibility verification",
                      "data-model.md", "Entity.field", "1–16 distinct applicable identities"):
            self.assertIn(token, text)
        template = (self.source / "templates/tasks-template.md").read_text()
        self.assertIn("(depends: T003, T004) (validation: web-browser)", template)
        self.assertNotIn("(scope:", template)

    def test_plan_contract(self):
        text = (self.source / "commands/speckit.plan.md").read_text()
        template = (self.source / "templates/plan-template.md").read_text()
        self.assert_hooks(text, "plan")
        for term in ("before Phase 0", "after Phase 1", "complete Complexity Tracking",
                     "linked ADR", "unresolved material product decisions", "Stop without inventing",
                     "MUST NOT be edited manually", "compatibility fixtures before consumers",
                     "TypeSpec as the canonical source", "risk-based test strategy",
                     "SPECIFY_FEATURE_NO_PERSIST=1", "symlink redirects", "regular spec.md",
                     "explicitly authorized", "resolve-template.sh plan-template --json"):
            self.assertIn(term, text)
        self.assertLess(text.index("--paths-only"), text.index("{SCRIPT}"))
        self.assertLess(text.index("regular spec.md"), text.index("hooks.before_plan"))
        gates = template.split("## Constitution Check")[1].split("## Design and Verification")[0]
        self.assertEqual(gates.count("[STATUS]"), 14)
        for term in ("ADR paths", "Simpler Alternative Rejected Because", "Mitigation",
                     "Risk-based test strategy", "consumer tests", "runtime validation"):
            self.assertIn(term, template)

    def test_analyze_contract(self):
        text = (self.source / "commands/speckit.analyze.md").read_text()
        self.assertLess(text.index("SPECIFY_FEATURE_NO_PERSIST=1"), text.index("{SCRIPT}"))
        self.assertLess(text.index("{SCRIPT}"), text.index("hooks.before_analyze"))
        for term in ("Never modify files", "Constitution Authority", "unresolved MUST violations as CRITICAL",
                     "Check mitigation tasks", "Cross-cutting inventory", "justified N/A", "Unknown applicability",
                     "Trace FRs and buildable SCs", "Entity.field", "risk-based test strategy",
                     "atomically with canonical changes", "cannot replace required gate evidence",
                     "sizing heuristics", "Never split a required atomic change", "confirmed delegated skip",
                     "Successful analysis may contain CRITICAL", "no deterministic compatibility or execution authority",
                     "at most 50 findings", "confirmed full semantic coverage"):
            self.assertIn(term, text)

    def test_hook_readiness(self):
        self.assert_hooks((self.source / "commands/speckit.specify.md").read_text())

    def test_clarify_interaction_instructions(self):
        text = (self.source / "commands/speckit.clarify.md").read_text()
        self.assert_hooks(text, "clarify")
        for phrase in (
            "Do not reopen accepted decisions", "A recommendation is not acceptance",
            "EXACTLY ONE question", "Maximum of 5 total questions", "Impact * Uncertainty",
            "clarification retries for a single question", "Why it matters",
            "Unknown applicability is never N/A", "History alone is insufficient",
            "Update normative sections", "Preserve existing IDs and history",
            "integrate and validate immediately", "### Session YYYY-MM-DD",
            "Quota-deferred material issues remain outstanding", "including early stops",
            "Never infer resolution from the question limit", "Never automatically start planning",
            "Reject symlink redirects", "SPECIFY_FEATURE_NO_PERSIST", "before each write",
            "Paths-only does not validate files", "stale, conflicting or uncertain selection",
        ):
            self.assertIn(phrase, text)

    def test_clarify_mapping_matches_mandatory_sections(self):
        text = (self.source / "commands/speckit.clarify.md").read_text()
        mapping = text.split("Then immediately apply")[1].split("7. Validation")[0]
        template = (self.source / "templates/spec-template.md").read_text()
        for line in template.splitlines():
            if line.startswith("## ") and line.endswith(" *(mandatory)*"):
                self.assertIn(line[3:].removesuffix(" *(mandatory)*"), mapping)
        for phrase in ("Canonical TypeSpec sources", "rule versions", "bounded metric labels",
                       "Risk-based test strategy", "Container lifecycle", "sticky assignment",
                       "false-acceptance limit", "Offline operation IDs", "child threat"):
            self.assertIn(phrase, text)
