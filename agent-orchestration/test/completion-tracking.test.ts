import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, it } from "node:test";
import { synchronizeTrustedTaskCompletionTracking } from "../src/workspace/completion-tracking.js";

const roots: string[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

function fixture(input: {
  readonly baseline: readonly string[];
  readonly t319Checked: boolean;
  readonly t320Checked: boolean;
}): string {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "lewo-completion-tracking-"));
  roots.push(root);
  const feature = path.join(root, "specs/001-language-profile-onboarding");
  const tasks = path.join(feature, "tasks");
  const scripts = path.join(root, "scripts/tasks");
  fs.mkdirSync(tasks, { recursive: true });
  fs.mkdirSync(scripts, { recursive: true });
  fs.writeFileSync(path.join(tasks, "manifest.txt"), "phase-25.md\n", "utf8");
  fs.writeFileSync(
    path.join(tasks, "phase-25.md"),
    `- [${input.t319Checked ? "x" : " "}] T319 previous\n` +
      `- [${input.t320Checked ? "x" : " "}] T320 current\n`,
    "utf8",
  );
  fs.writeFileSync(
    path.join(feature, "development-baseline.json"),
    `${JSON.stringify(
      {
        schemaVersion: "development-completion-baseline/1",
        completedSourceTaskIds: input.baseline,
      },
      null,
      2,
    )}\n`,
    "utf8",
  );
  fs.writeFileSync(
    path.join(feature, "tasks.md"),
    [
      "| Item | Value |",
      "| --- | --- |",
      "| Completed phases | 1–24 |",
      "| Completed tasks | 319 / 332 |",
      "| Active phase | 25 |",
      "| Next incomplete task | T320 |",
      "",
    ].join("\n"),
    "utf8",
  );
  for (const name of [
    "generate-language-profile-onboarding-tasks.py",
    "verify-language-profile-onboarding-tasks.py",
  ]) {
    fs.writeFileSync(path.join(scripts, name), "raise SystemExit(0)\n", "utf8");
  }
  return root;
}

function synchronize(root: string): void {
  synchronizeTrustedTaskCompletionTracking({
    repositoryKey: "lewo",
    worktreeAbs: root,
    taskKey: "t320",
  });
}

describe("trusted completion tracking finalization", () => {
  it("repairs a current-task checkbox whose baseline entry was dropped", () => {
    const root = fixture({
      baseline: ["T319"],
      t319Checked: true,
      t320Checked: true,
    });

    synchronize(root);

    const baseline = JSON.parse(
      fs.readFileSync(
        path.join(
          root,
          "specs/001-language-profile-onboarding/development-baseline.json",
        ),
        "utf8",
      ),
    ) as { completedSourceTaskIds: string[] };
    assert.deepEqual(baseline.completedSourceTaskIds, ["T319", "T320"]);
  });

  it("repairs a current-task baseline entry whose checkbox was dropped", () => {
    const root = fixture({
      baseline: ["T319", "T320"],
      t319Checked: true,
      t320Checked: false,
    });

    synchronize(root);

    const phase = fs.readFileSync(
      path.join(
        root,
        "specs/001-language-profile-onboarding/tasks/phase-25.md",
      ),
      "utf8",
    );
    assert.match(phase, /^- \[x\] T320\b/m);
  });

  it("uses the canonical no-active-phase marker after the final task", () => {
    const root = fixture({
      baseline: ["T319"],
      t319Checked: true,
      t320Checked: false,
    });

    synchronize(root);

    const compact = fs.readFileSync(
      path.join(root, "specs/001-language-profile-onboarding/tasks.md"),
      "utf8",
    );
    assert.match(compact, /^\| Active phase \| none \|$/m);
    assert.match(compact, /^\| Next incomplete task \| none \|$/m);
  });

  it("still rejects a mismatch for any previously completed task", () => {
    const root = fixture({
      baseline: ["T319"],
      t319Checked: false,
      t320Checked: false,
    });

    assert.throws(() => synchronize(root), /baseline and checkbox disagree for T319/);
  });
});
