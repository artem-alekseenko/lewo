"""Synthetic negative fixtures and explicitly requested real candidate proof."""
from datetime import date
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import yaml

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
        self.proposal = life.proposed(OWNER)

    def test_eight_replacements(self):
        self.assertEqual(set(f.CONTRIBUTIONS), {("command", "speckit." + n) for n in ("tasks", "specify", "clarify", "plan", "analyze")}
                         | {("template", n + "-template") for n in ("tasks", "spec", "plan")})
        self.assertEqual(life.candidate(OWNER), self.proposal["candidate"])
        self.assertEqual(f.sha256(self.source / "templates/tasks-template.md"),
                         "41dbc7c249269b40e5c5bb456604e97cba02c50efed64dae522b26ca587134b3")

    def test_missing_or_redirected(self):
        for relative in ("commands/speckit.analyze.md", "commands/speckit.tasks.md", "templates/tasks-template.md",
                         "commands/speckit.plan.md", "templates/plan-template.md",
                         "commands/speckit.clarify.md", "commands/speckit.specify.md", "templates/spec-template.md"):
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
        for command in ("speckit.analyze", "speckit.specify", "speckit.clarify", "speckit.plan", "plan-template", "speckit.tasks", "tasks-template"):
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

    def test_unknown_drift_cannot_force(self):
        for relative in life.CONFIG:
            shutil.copy(OWNER / relative, self.root / relative)
        for folder in [".agents", ".cursor", ".specify"]:
            (self.root / folder).mkdir()
        for name in ("integration.json", "init-options.json"):
            (self.root / ".specify" / name).write_text("{}")
        skill = self.root / ".cursor/skills/speckit-specify/SKILL.md"
        clarify = self.root / ".cursor/skills/speckit-clarify/SKILL.md"
        template = self.root / ".specify/presets/lewo/templates/spec-template.md"
        plan = self.root / ".cursor/skills/speckit-plan/SKILL.md"
        plan_template = template.with_name("plan-template.md")
        tasks = self.root / ".cursor/skills/speckit-tasks/SKILL.md"
        analyze = self.root / ".cursor/skills/speckit-analyze/SKILL.md"
        tasks_template = template.with_name("tasks-template.md")
        for path in (skill, clarify, template, plan, plan_template, tasks, tasks_template, analyze):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text("fixture")
        manifest = self.root / ".specify/fixture.json"
        manifest.write_text("{}")
        (self.root / ".specify/integration.json").write_text(json.dumps(dict(
            version="test", installed_integrations=[], default_integration="cursor-agent")))
        self.proposal["states"][5] = life.installation(self.root)
        for target, changed in ((template, None), (skill, None), (clarify, None),
                                (plan, None), (plan_template, None), (manifest, plan),
                                (tasks, None), (tasks_template, None), (manifest, tasks),
                                (analyze, None), (manifest, analyze), (manifest, skill), (manifest, clarify)):
            if target == manifest:
                changed.write_text("unknown")
                manifest.write_text(json.dumps(dict(files={str(changed.relative_to(self.root)): f.sha256(changed)})))
                self.assertEqual(f.manifest_drift(self.root, manifest), [])
            else:
                target.write_text("unknown")
            with patch.object(life, "identity"), patch.object(life, "git"), patch.object(
                    life, "runtime", return_value=dict(preset_valid=True)), patch.object(
                    life, "execute") as execute:
                with self.assertRaisesRegex(ValueError, "Unreviewed reconciliation"):
                    life.apply(self.root, self.proposal, "reconcile", [])
                execute.assert_not_called()
            if changed:
                changed.write_text("fixture")
                manifest.write_text("{}")
            else:
                target.write_text("fixture")

    def test_proposal_cannot_activate(self):
        report = life.status(OWNER)
        self.assertFalse(report["activation"])
        self.assertFalse(report["reviewed"])
        for action in ("install", "reconcile"):
            self.assertEqual(life.plan(OWNER, action, report)["cli"], [])

    def test_history_separate(self):
        historical = life.receipt(OWNER, "expected.json")
        self.assertNotEqual(historical["candidate"], self.proposal["candidate"])
        self.assertEqual(historical["historical_receipt"], f.sha256(f.ROOT / "experiment.json"))
        with patch.object(life, "execute") as execute, self.assertRaisesRegex(ValueError, "candidate"):
            life.prepare(OWNER, {})
        execute.assert_not_called()

    @unittest.skipUnless(os.getenv("SK_HISTORY_TESTS") == "1", "explicit expanded integration")
    def test_real_install_repair_and_repeat(self):
        report = {}
        life.experiment(OWNER, report, self.proposal)
        self.assertFalse(report["activation"])
        self.assertEqual([op["after"] for op in report["operations"] if "after" in op],
                         self.proposal["states"][1:])
        self.assertEqual(report["repeat_forces"], 0)
        self.assertEqual(report["repeated"], ["reconcile", "install"])
        self.assertEqual(set(report["final"]["effective"]["checked"]), {
            str(path).replace("-tasks/", "-" + name + "/")
            for path in f.SKILLS.values() for name in ("specify", "tasks", "clarify", "plan", "analyze")
        } | {"spec-template", "tasks-template", "plan-template"})
        auth = report["operations"][2 + len(life.INSTALL)]["authorization"]
        self.assertEqual(auth["plan"]["permitted_stale"], self.proposal["stale"])
        self.assertEqual(auth["plan"]["cli"], life.REPAIR)
        self.assertEqual(report["final"]["artifacts"]["drift"], {"codex": [], "cursor-agent": [], "speckit": []})
        self.check_plan_setup(Path(report["target"]))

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
        # Construct synthetic outputs from source and check against independent CLI digests.
        digests = {
            "analyze": ["e50ed3b0e3ac5d388236ed400688ee13fd9f8cab98ba16a39390b31fb761c7f6",
                        "00e7b68f9635170ddf65ad5fb7e9f6ce54fe2902128af5b8258958c1c47b95df"],
            "plan": ["4f924ceecadfe6f9b75723af29abb140890d676cba63d6ed6ad21b450f2d0ca0",
                     "e88bbc756bf5b22f0b25ab56e548cf585d881c2c7af1c2c428387e8272d1998e"],
            "clarify": ["49c35e63ff4ddd05fc1fcb9e06b1114464728406468412a7a83f3595e0de94c4",
                        "4c922ff23ee20b3e13559bba458bf70ec8534db4227e04fe4dcf5460c8d12a3f"],
            "tasks": ["879283f493af2d3cc2461438bd5e9bbeb0a91745a886253bcf2355c9fcf77955",
                      "ab2588c25706e6aa25e1f0eeb1c4afc0db3fca3b2451cbaaf363a0a18b313267"],
            "specify": ["4391f9ac80f695b3b5fdb791924e3939dca3ef8eca5dee652cc540b89bfc1357",
                        "acededa8cb27169aac4fe76bd7999cb3b1e70a570fbc668297706a99a10d9ba6"],
        }
        output = self.root / "synthetic.md"
        for name, hashes in digests.items():
            source = self.source / f"commands/speckit.{name}.md"
            _, header, body = source.read_text().split("---\n", 2)
            meta = yaml.safe_load(header)
            fields = dict(name="speckit-" + name, description=meta["description"],
                          compatibility="Requires spec-kit project structure with .specify/ directory",
                          metadata=dict(author="github-spec-kit", source="preset:lewo", version="0.1.0"))
            for agent, prefix, digest in zip(("codex", "cursor-agent"), ("$", "/"), hashes):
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
                output.write_text(text)
                self.assertEqual(f.sha256(output), digest, (agent, name))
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
        self.assertLess(text.index("Protect existing tasks.md"), text.index("{SCRIPT}"))
        for token in ("SPECIFY_FEATURE_NO_PERSIST=1", "TASKS_TEMPLATE_CONTENT", "symlink redirects",
                      "Never edit a bound plan", "one selected product task", "1–3 checkable",
                      "1–6 files", "≤300", "~450 characters excluding", "do not use `(scope:",
                      "duplicate references", "never overrides prerequisites", "risk-based tests",
                      "before story acceptance", "pinned generation → compatibility verification",
                      "data-model.md", "Entity.field", "1–16 distinct applicable identities"):
            self.assertIn(token, text)
        template = (self.source / "templates/tasks-template.md").read_text()
        self.assertIn("(depends: T003, T004) (validation: web-browser)", template)
        self.assertNotIn("(scope:", template)

    def test_previous_tasks_evidence(self):
        revision = "2c7cf322445735e934481198b0f8a4f7903251a4"
        for name, digest in {
            "commands/speckit.tasks.md": "0f6bb786820dcc90103731023d16e2fa718d5689142d51410cbb4ce6b8cd7b14",
            "templates/tasks-template.md": "24720b35b98cbffe1a5c580c526a6f80d8fc1c9b447281833b6c44a9045d3114",
        }.items():
            blob = subprocess.check_output(["git", "show", f"{revision}:tooling/speckit/lewo-preset/{name}"],
                                           cwd=OWNER)
            self.assertEqual(hashlib.sha256(blob).hexdigest(), digest)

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

    def test_immutable_history_and_policy(self):
        for name, digest in {
            "lewo-preset/commands/speckit.clarify.md": "bff7bcb3582babca6e78e35bade6bb491ce95ed7a221371cbf7e264668c5764e",
            "legacy-review.json": "da702f07b9fa076a091a2a573c3acc08017232790218f3aa40c13f43b09c28a4",
            "lewo-preset/commands/speckit.specify.md": "2b175724958d635a0e24f240758d2a628f186ca64da3bb845cab2ddb9dc9167e",
            "experiment.json": "4d1c0366f97b78b4213ab18c9bf27ca9066f1c0aa3f574fadcc82d6ce5c17da3",
            "expected.json": "547175b9edd90bb36c46870d54f1c8197ad9e1b5cd0de2c03a353491b383ac22",
            "lewo-preset/commands/speckit.tasks.md": "b00cfb2ea77801b1ea03f5cf2b78e7b21034cfe0f147726f1cce94198b95caf6",
            "lewo-preset/templates/spec-template.md": "4a53b550943a81966fa3c410874ec2c403b4838469ae1a23e1e9652a4723ae81",
        }.items():
            self.assertEqual(f.sha256(f.ROOT / name), digest)

    def test_explicit_profile(self):
        report = life.status(OWNER, self.proposal)
        self.assertFalse(report["reviewed"] or report["activation"] or report["complete"])
        self.assertEqual(report["technical_review"], "proposed")
        self.assertEqual(life.plan(OWNER, "install", report)["cli"], life.INSTALL + life.REPAIR)
        self.assertEqual(life.plan(OWNER, "reconcile", report)["cli"], [])
        self.assertEqual(set(report["stale"]), {
            ".cursor/skills/speckit-analyze/SKILL.md",
            ".cursor/skills/speckit-plan/SKILL.md", ".cursor/skills/speckit-clarify/SKILL.md",
            ".cursor/skills/speckit-specify/SKILL.md", ".cursor/skills/speckit-tasks/SKILL.md"})

    def test_profile_and_destination_arguments(self):
        for args in (["install"], ["reconcile"], ["install", "--experiment", str(self.root)],
                     ["reconcile", "--experiment", "--destination", str(self.root)]):
            with patch("sys.argv", ["speckit", *args, "--profile", "proposed"]), patch(
                    "sys.stderr"), patch.object(life, "experiment") as experiment, patch.object(
                    life, "execute") as run, self.assertRaises(SystemExit) as error:
                life.main(OWNER)
            self.assertEqual(error.exception.code, 2)
            experiment.assert_not_called()
            run.assert_not_called()

    def test_profile_tampering_stops_before_clone(self):
        for relative in life.CONFIG:
            shutil.copy(OWNER / relative, self.root / relative)
        path = self.root / life.TOOLS / "candidate.json"
        with patch.object(life, "identity"), patch.object(life, "git"), patch.object(
                life, "execute") as run, patch.object(life.tempfile, "mkdtemp") as allocate:
            for data in ("{", "{}", '{"states":[],"states":[]}', json.dumps(dict(self.proposal, stale={}))):
                path.write_text(data)
                with self.assertRaises(ValueError):
                    life.experiment(self.root, {}, self.proposal)
            shutil.copy(f.ROOT / "candidate.json", path)
            for relative in [*life.CONFIG, life.SOURCE / "commands/speckit.analyze.md", life.SOURCE / "commands/speckit.specify.md",
                             life.SOURCE / "commands/speckit.clarify.md", life.SOURCE / "commands/speckit.plan.md",
                             life.SOURCE / "templates/plan-template.md"]:
                target = self.root / relative
                original = target.read_bytes()
                target.write_bytes(original + b" ")
                with self.assertRaisesRegex(ValueError, "candidate inputs"):
                    life.experiment(self.root, {}, self.proposal)
                target.write_bytes(original)
            with patch.object(life, "installation", return_value={}), self.assertRaisesRegex(
                    ValueError, "Unknown caller"):
                life.experiment(self.root, {}, self.proposal)
            run.assert_not_called()
            allocate.assert_not_called()

    def test_extra_template_uses_shared_verifier(self):
        name = "synthetic-template"
        relative = "templates/synthetic-template.md"
        (self.source / relative).write_text("synthetic only")
        self.manifest["provides"]["templates"].append(
            dict(type="template", name=name, file=relative, strategy="replace"))
        (self.source / "preset.yml").write_text(yaml.safe_dump(self.manifest))
        mirror = self.root / ".specify/presets/lewo"
        shutil.copytree(self.source, mirror)
        registry = dict(source="local", enabled=True, priority=5, version="0.1.0",
                        manifest_hash="sha256:" + f.sha256(mirror / "preset.yml"))
        for key, sep in (("registered_commands", "."), ("registered_skills", "-")):
            registry[key] = {a: ["speckit" + sep + n for n in ("tasks", "specify", "clarify", "plan", "analyze")] for a in f.SKILLS}
        (mirror.parent / ".registry").write_text(json.dumps(dict(presets=dict(lewo=registry))))

        def resolve(root, args, log):
            self.assertNotIn("--force", args)
            template = args[-2].removeprefix("template:")
            item = mirror / "templates" / (template + ".md")
            if args[0] == "cli":
                return json.dumps(dict(stack=[dict(active=True, presetId="lewo", strategy="replace",
                                                   sourcePath=str(item.relative_to(root)))]))
            return json.dumps(dict(TEMPLATE_NAME=template, TEMPLATE_CONTENT=item.read_text()))

        with patch.dict(f.CONTRIBUTIONS, {("template", name): relative}), patch.object(
                life, "execute", side_effect=resolve), patch.object(f, "compare_skill") as skills:
            manifest = f.preset_manifest(self.source, self.release)
            report = life.effective(self.root, manifest)
            self.assertIn(name, report["checked"])
            self.assertEqual(skills.call_count, 10)
            (mirror / relative).write_text("unexpected")
            with self.assertRaisesRegex(ValueError, "Installed copy"):
                life.effective(self.root, manifest)

    def test_stale_records_bind_paths_and_both_hashes(self):
        # Match the installation fingerprint in this synthetic fixture so the
        # independent stale-record check must reject a wrong path or digest.
        state = self.proposal["states"][len(life.INSTALL)]
        folder = self.root / ".specify/integrations"
        folder.mkdir(parents=True)
        registry = dict(default_integration=life.DEFAULT, version="fixture",
                        installed_integrations=[*f.SKILLS, *life.HISTORICAL])
        (folder.parent / "integration.json").write_text(json.dumps(registry))
        for name in (*f.SKILLS, "speckit"):
            (folder / (name + ".manifest.json")).touch()
        stale = self.proposal["stale"]

        def inspect(root, manifest):
            if manifest.name != "cursor-agent.manifest.json":
                return dict(drift=[])
            return dict(drift=sorted(stale), recorded={k: v["recorded"] for k, v in stale.items()},
                        actual={k: v["actual"] for k, v in stale.items()})

        with patch.object(life, "installation", return_value=state), patch.object(
                f, "inspect_manifest", side_effect=inspect), patch.object(life, "identity"), patch.object(
                life, "execute") as run:
            self.assertEqual(life.snapshot(self.root, self.proposal)["state"], "authorized-drift")
            for key in ("recorded", "actual", "path"):
                changes = json.loads(json.dumps(stale))
                first = next(iter(changes))
                if key == "path":
                    changes["other"] = changes.pop(first)
                else:
                    changes[first][key] = "0" * 64
                with self.assertRaisesRegex(ValueError, "stale records"):
                    life.apply(self.root, dict(self.proposal, stale=changes), "reconcile", [])
            run.assert_not_called()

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
