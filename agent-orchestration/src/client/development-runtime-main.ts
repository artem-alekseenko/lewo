/**
 * CLI entry for local DevelopmentRun runtime lifecycle.
 *
 *   npm run development:runtime [-- --with-publisher] [-- --smoke]
 *   npm run development:runtime:status
 *   npm run development:runtime:down
 */

import {
  getDevelopmentRuntimeStatus,
  startDevelopmentRuntime,
  stopDevelopmentRuntime,
} from "./development-runtime.js";
import { describeDevelopmentRuntimeFreshness } from "../runtime/development-runtime-freshness.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";

function parseStartFlags(argv: string[]): {
  withPublisher: boolean;
  smoke: boolean;
} {
  let withPublisher = false;
  let smoke = false;
  for (const token of argv) {
    if (token === "--with-publisher") {
      withPublisher = true;
      continue;
    }
    if (token === "--smoke") {
      smoke = true;
      continue;
    }
    throw new Error(`unknown flag ${token}`);
  }
  return { withPublisher, smoke };
}

async function main(): Promise<void> {
  const command = process.argv[2] ?? "start";
  try {
    if (command === "start") {
      const { withPublisher, smoke } = parseStartFlags(process.argv.slice(3));
      await startDevelopmentRuntime({ withPublisher, smoke });
      return;
    }
    if (command === "status") {
      const report = describeDevelopmentRuntimeFreshness();
      process.stdout.write(`${JSON.stringify(report, null, 2)}\n`);
      return;
    }
    if (command === "down") {
      stopDevelopmentRuntime();
      return;
    }
    throw new Error(
      `usage: development-runtime-main.js <start|status|down> [--with-publisher] [--smoke]`,
    );
  } catch (error) {
    const message =
      error instanceof Error
        ? error.message
        : isOrchestrationBoundaryError(error)
          ? error.message
          : "development runtime failed";
    process.stderr.write(`${message}\n`);
    process.exitCode = 1;
  }
}

void main();
