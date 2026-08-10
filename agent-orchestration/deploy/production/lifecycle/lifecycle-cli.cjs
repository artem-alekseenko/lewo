#!/usr/bin/env node
/**
 * Thin CJS shim installed under /usr/local/lib/lewo-agent-orchestration/lifecycle/.
 * Resolves the lifecycle CLI from the current release dist (or LEWO_LIFECYCLE_DIST).
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");
const { spawnSync } = require("node:child_process");

const releaseRoot =
  process.env.LEWO_RELEASE_ROOT || "/opt/lewo-agent-orchestration";
const distOverride = process.env.LEWO_LIFECYCLE_DIST;
const candidates = [
  distOverride,
  path.join(releaseRoot, "current/agent-orchestration/dist/lifecycle/cli.js"),
  path.resolve(__dirname, "../../../../../../agent-orchestration/dist/lifecycle/cli.js"),
].filter(Boolean);

let cli = null;
for (const c of candidates) {
  if (c && fs.existsSync(c)) {
    cli = c;
    break;
  }
}
if (!cli) {
  console.error("lifecycle CLI dist not found; build agent-orchestration first");
  process.exit(2);
}

const result = spawnSync(process.execPath, [cli, ...process.argv.slice(2)], {
  stdio: "inherit",
  env: process.env,
});
process.exit(result.status == null ? 2 : result.status);
