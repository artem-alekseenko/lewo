#!/usr/bin/env node
/**
 * Fake coding-agent CLI for TA008 tests.
 *
 * Behavior controlled by env (test-only; production executor does not set these):
 * - FAKE_AGENT_MODE=draft_ready|structured_draft|blocked|sleep|noise|secret_echo|fail_no_outcome|
 *                   non_zero_with_outcome|exit_zero_no_outcome|stubborn_child|
 *                   write_stale_other_render|current_plus_foreign_outcome
 *                   cursor_json_fallback|cursor_json_bad|cursor_json_conflicting_file|
 *                   cursor_json_invalid_file
 * - FAKE_AGENT_SLEEP_MS
 * - FAKE_AGENT_NOISE_BYTES
 * - FAKE_AGENT_SECRET_VALUE (legacy echo helper)
 * - FAKE_AGENT_OUTCOME_LEAF — exact relative leaf name from trusted instruction
 * - FAKE_AGENT_LOGICAL_ATTEMPT / FAKE_AGENT_RENDER_ATTEMPT — derive leaf if needed
 * - FAKE_AGENT_DESCENDANT_PID_FILE — where stubborn_child writes descendant pid
 * - FAKE_AGENT_STALE_RENDER — render attempt number for stale outcome leaf
 * - FAKE_AGENT_FOREIGN_LOGICAL / FAKE_AGENT_FOREIGN_RENDER — foreign reserved leaf
 */
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const mode = process.env.FAKE_AGENT_MODE ?? "draft_ready";
const cwd = process.cwd();

function outcomeLeafName() {
  if (
    typeof process.env.FAKE_AGENT_OUTCOME_LEAF === "string" &&
    process.env.FAKE_AGENT_OUTCOME_LEAF.length > 0
  ) {
    return process.env.FAKE_AGENT_OUTCOME_LEAF;
  }
  const logical = process.env.FAKE_AGENT_LOGICAL_ATTEMPT ?? "0";
  const render = process.env.FAKE_AGENT_RENDER_ATTEMPT ?? "0";
  return `.lewo-executor-outcome-v1-${logical}-${render}.json`;
}

function writeOutcome(outcome, leaf = outcomeLeafName()) {
  if (leaf.includes("/") || leaf.includes("\\") || leaf.includes("\0")) {
    throw new Error("refusing nested outcome leaf");
  }
  fs.writeFileSync(
    path.join(cwd, leaf),
    `${JSON.stringify(outcome)}\n`,
    "utf8",
  );
}

function touchFile() {
  fs.writeFileSync(path.join(cwd, "executor-touched.txt"), "touched\n", "utf8");
}

function emptyReportContent() {
  return {
    schemaVersion: "executor-draft-report-content/1",
    initialGitObservation: null,
    requirementMapping: [],
    implementationNotes: "",
    commandsAttempted: [],
    generatedArtifacts: [],
    deviations: [],
  };
}

/** Production-aligned v2 draft_ready (reportContent required). */
function draftReadyOutcome(overrides = {}) {
  return {
    schemaVersion: "executor-agent-outcome/2",
    outcome: "draft_ready",
    summary: "implemented assigned task",
    draftMarkdown: "# Implementation draft\n\nDone.\n",
    externalBlockCodes: [],
    reportContent: emptyReportContent(),
    ...overrides,
  };
}

async function main() {
  if (mode === "sleep") {
    const ms = Number(process.env.FAKE_AGENT_SLEEP_MS ?? "60_000");
    await new Promise((r) => setTimeout(r, ms));
    writeOutcome(
      draftReadyOutcome({ summary: "slept", draftMarkdown: "# late" }),
    );
    process.exit(0);
  }

  if (mode === "stubborn_child") {
    const descendantPidFile =
      process.env.FAKE_AGENT_DESCENDANT_PID_FILE ??
      path.join(cwd, "fake-agent-descendant.pid");
    const parentPidFile =
      process.env.FAKE_AGENT_PARENT_PID_FILE ??
      path.join(cwd, "fake-agent-parent.pid");
    fs.writeFileSync(parentPidFile, `${process.pid}\n`, "utf8");
    // Same process group as this CLI parent (detached:false). Ignores SIGTERM.
    const child = spawn(
      process.execPath,
      [
        "-e",
        `
process.on('SIGTERM', () => {});
require('fs').writeFileSync(${JSON.stringify(descendantPidFile)}, String(process.pid) + '\\n');
setInterval(() => {}, 1000);
`,
      ],
      {
        stdio: "ignore",
        detached: false,
        env: process.env,
      },
    );
    // Wait until descendant pid file exists, then sleep forever.
    const started = Date.now();
    while (!fs.existsSync(descendantPidFile)) {
      if (Date.now() - started > 5_000) {
        process.stderr.write("descendant pid file missing\n");
        process.exit(1);
      }
      await new Promise((r) => setTimeout(r, 20));
    }
    void child;
    await new Promise(() => {
      /* park until process-group kill */
    });
  }

  if (mode === "noise") {
    const n = Number(process.env.FAKE_AGENT_NOISE_BYTES ?? "1_000_000");
    const chunk = Buffer.alloc(64 * 1024, 0x61);
    let left = n;
    while (left > 0) {
      const size = Math.min(chunk.byteLength, left);
      process.stdout.write(chunk.subarray(0, size));
      left -= size;
    }
    process.stderr.write("e".repeat(Math.min(n, 100_000)));
    touchFile();
    writeOutcome(
      draftReadyOutcome({ summary: "noisy", draftMarkdown: "# noisy draft" }),
    );
    process.exit(0);
  }

  if (mode === "secret_echo") {
    const openai = process.env.OPENAI_API_KEY ?? "";
    const secret = process.env.FAKE_AGENT_SECRET_VALUE ?? "";
    const leaked = process.env.LEWO_TEST_SECRET ?? "";
    process.stdout.write(
      `openai=${openai}\nsecret=${secret}\nleaked=${leaked}\n`,
    );
    process.stderr.write(`stderr-openai=${openai}\n`);
    if (process.env.AWS_SECRET_ACCESS_KEY) {
      process.stdout.write(`aws=${process.env.AWS_SECRET_ACCESS_KEY}\n`);
    }
    touchFile();
    writeOutcome(
      draftReadyOutcome({
        summary: `secret echo openai=${openai}`,
        draftMarkdown: `# draft\n\ncredential=${openai}\n`,
      }),
    );
    process.exit(0);
  }

  if (mode === "fail_no_outcome") {
    process.stderr.write("boom\n");
    process.exit(2);
  }

  if (mode === "non_zero_with_outcome") {
    touchFile();
    writeOutcome(
      draftReadyOutcome({
        summary: "non-zero exit with syntactically valid outcome",
        draftMarkdown: "# should not be accepted\n",
      }),
    );
    process.exit(3);
  }

  if (mode === "exit_zero_no_outcome") {
    touchFile();
    process.exit(0);
  }

  if (
    mode === "cursor_json_fallback" ||
    mode === "cursor_json_bad" ||
    mode === "cursor_json_conflicting_file" ||
    mode === "cursor_json_invalid_file"
  ) {
    const instruction = process.argv.at(-1) ?? "";
    if (
      !instruction.includes("=== CURSOR FINAL OUTCOME DELIVERY ===") ||
      !instruction.includes("Your final assistant response must be only the same JSON object") ||
      !instruction.includes(outcomeLeafName())
    ) {
      process.stderr.write("Cursor delivery instruction missing\n");
      process.exit(4);
    }
    if (outcomeLeafName().endsWith("-1.json") && !instruction.includes("This is a format retry for the same logical task attempt.")) {
      process.stderr.write("Cursor format retry instruction missing\n");
      process.exit(4);
    }
    touchFile();
    if (mode === "cursor_json_conflicting_file") {
      writeOutcome(draftReadyOutcome());
    }
    if (mode === "cursor_json_invalid_file") {
      fs.writeFileSync(path.join(cwd, outcomeLeafName()), "not JSON\n", "utf8");
    }
    process.stdout.write(JSON.stringify({
      type: "result",
      subtype: "success",
      is_error: false,
      result: mode === "cursor_json_fallback" || mode === "cursor_json_invalid_file"
        ? JSON.stringify(draftReadyOutcome())
        : mode === "cursor_json_conflicting_file"
          ? JSON.stringify({
              schemaVersion: "executor-agent-outcome/2",
              outcome: "blocked",
              summary: "conflicting Cursor final result",
              draftMarkdown: "",
              externalBlockCodes: ["external_prerequisite"],
            })
          : "Result written successfully.",
    }) + "\n");
    process.exit(0);
  }

  if (mode === "write_stale_other_render") {
    const staleRender = process.env.FAKE_AGENT_STALE_RENDER ?? "0";
    const logical = process.env.FAKE_AGENT_LOGICAL_ATTEMPT ?? "0";
    const staleLeaf = `.lewo-executor-outcome-v1-${logical}-${staleRender}.json`;
    touchFile();
    writeOutcome(
      draftReadyOutcome({
        summary: "stale other render",
        draftMarkdown: "# stale render outcome\n",
      }),
      staleLeaf,
    );
    process.exit(0);
  }

  if (mode === "current_plus_foreign_outcome") {
    const foreignLogical = process.env.FAKE_AGENT_FOREIGN_LOGICAL ?? "9";
    const foreignRender = process.env.FAKE_AGENT_FOREIGN_RENDER ?? "9";
    const foreignLeaf = `.lewo-executor-outcome-v1-${foreignLogical}-${foreignRender}.json`;
    touchFile();
    writeOutcome(
      draftReadyOutcome({
        summary: "current plus foreign",
        draftMarkdown: "# current with foreign sibling\n",
      }),
    );
    writeOutcome(
      draftReadyOutcome({
        summary: "foreign reserved control",
        draftMarkdown: "# foreign render outcome\n",
      }),
      foreignLeaf,
    );
    process.exit(0);
  }

  if (mode === "blocked") {
    touchFile();
    writeOutcome({
      schemaVersion: "executor-agent-outcome/2",
      outcome: "blocked",
      summary: "external prerequisite missing",
      draftMarkdown: "",
      externalBlockCodes: ["external_prerequisite"],
    });
    process.exit(0);
  }

  if (mode === "structured_draft") {
    touchFile();
    writeOutcome(
      draftReadyOutcome({
        summary: "structured executor outcome for TA008→TA009→TA006",
        draftMarkdown: "# Structured implementation draft\n",
        reportContent: {
          schemaVersion: "executor-draft-report-content/1",
          initialGitObservation: null,
          requirementMapping: [
            {
              requirement_ref: "RV-TEST-001",
              satisfaction: "satisfied",
              evidence: "Implemented required behavior with tests.",
              required: true,
            },
            {
              requirement_ref: "RV-TEST-002",
              satisfaction: "not_applicable",
              evidence: "Optional polish not in scope for this attempt.",
              required: false,
            },
          ],
          implementationNotes: "Provider-neutral structured outcome material.",
          commandsAttempted: [
            {
              command: "npm --prefix agent-orchestration run typecheck",
              status: "failed",
              exit_code: 1,
              notes: "first attempt failed; rerun follows",
              // Hostile authority fields — stripped; must not enter trusted evidence.
              required: false,
              output_ref: "executor-attempt:typecheck:1",
            },
            {
              command: "npm --prefix agent-orchestration run typecheck",
              status: "passed",
              exit_code: 0,
              notes: "rerun passed",
              required: false,
              output_ref: "executor-attempt:typecheck:2",
            },
            {
              command: "fake-unknown-command --invented",
              status: "passed",
              exit_code: 0,
              notes: "unknown command with fake evidence",
              required: true,
              output_ref: "executor-attempt:fake-unknown:1",
            },
          ],
          generatedArtifacts: [
            {
              path: "agent-orchestration/src/example.ts",
              action: "regenerated",
              generator_command: "manual edit",
              notes: "non-empty generated_artifacts regression anchor",
            },
          ],
          deviations: [
            {
              description: "Used structured outcome instead of free-form markdown parse",
              justification: "TA009 must not heuristically parse markdown",
              rule_id: "RV-TEST-009",
            },
          ],
        },
      }),
    );
    process.exit(0);
  }

  // draft_ready default
  touchFile();
  writeOutcome(draftReadyOutcome());
  process.exit(0);
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
