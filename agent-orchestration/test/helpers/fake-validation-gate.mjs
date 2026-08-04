#!/usr/bin/env node
/**
 * Deterministic fake validation gate for TA009 subprocess tests.
 *
 * Env:
 * - FAKE_GATE_MODE: pass | fail | env_block | sleep | fake_revision | secret_echo |
 *                   exit_127 | mutate_worktree
 * - FAKE_GATE_SLEEP_MS: sleep duration
 * - FAKE_GATE_SECRET_VALUE: value that must not be persisted by validation Worker
 * - FAKE_GATE_DESCENDANT_PID_FILE: write stubborn descendant pid
 * - FAKE_GATE_MUTATE_PATH: repo-relative path to modify for mutate_worktree
 */
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const mode = process.env.FAKE_GATE_MODE ?? "pass";

if (mode === "sleep" || mode === "stubborn") {
  const sleepMs = Number(process.env.FAKE_GATE_SLEEP_MS ?? "60000");
  if (mode === "stubborn") {
    const child = spawn(
      process.execPath,
      [
        "-e",
        `
        process.on('SIGTERM', () => {});
        setInterval(() => {}, 1000);
        `,
      ],
      { detached: true, stdio: "ignore" },
    );
    child.unref();
    const pidFile = process.env.FAKE_GATE_DESCENDANT_PID_FILE;
    if (pidFile && child.pid) {
      fs.writeFileSync(pidFile, String(child.pid), "utf8");
    }
  }
  await new Promise((r) => setTimeout(r, sleepMs));
  process.exit(0);
}

if (mode === "fail") {
  process.stderr.write("assertion failed: implementation defect\n");
  process.exit(1);
}

if (mode === "env_block") {
  process.stderr.write("docker engine is not available\n");
  process.exit(1);
}

if (mode === "fake_revision") {
  process.stdout.write(
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n" +
      "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n",
  );
  process.exit(0);
}

if (mode === "secret_echo") {
  const secret = process.env.FAKE_GATE_SECRET_VALUE ?? "";
  process.stdout.write(`secret=${secret}\n`);
  // Also try to read a credential-looking env if forwarded (should not be).
  process.stdout.write(`openai=${process.env.OPENAI_API_KEY ?? ""}\n`);
  process.exit(0);
}

if (mode === "exit_127") {
  process.stderr.write("command not found simulation\n");
  process.exit(127);
}

if (mode === "mutate_worktree") {
  const relative = process.env.FAKE_GATE_MUTATE_PATH ?? "mutated-by-validation.txt";
  if (relative.includes("\0") || path.isAbsolute(relative)) {
    process.stderr.write("refusing unsafe mutate path\n");
    process.exit(2);
  }
  const target = path.resolve(process.cwd(), relative);
  fs.writeFileSync(target, `mutated-by-validation ${Date.now()}\n`, "utf8");
  process.stdout.write("mutated\n");
  process.exit(0);
}

process.stdout.write("ok\n");
process.exit(0);
