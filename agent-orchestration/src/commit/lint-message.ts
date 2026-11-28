import { spawnSync } from "node:child_process";
import path from "node:path";
import { failCommit } from "./errors.js";

export function lintCommitMessage(message: string): void {
  const config = require.resolve("#commitlint-config");
  const cli = path.join(path.dirname(require.resolve("@commitlint/cli/package.json")), "cli.js");
  const result = spawnSync(process.execPath, [cli, "--config", config, "--strict"], {
    cwd: path.dirname(config),
    input: message,
    encoding: "utf8",
    timeout: 10_000,
  });
  if (result.status !== 0) {
    const detail = result.error
      ? `commitlint could not run: ${result.error.message}`
      : `commitlint rejected the commit message: ${(result.stdout || result.stderr).trim()}`;
    failCommit("commit_failed_technical", detail);
  }
}
