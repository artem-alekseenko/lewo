/**
 * CLI entry: npm run development:preflight
 *
 * Adopt-mode readiness checks before development:adopt. No model inference.
 *
 * Required flags (same plan/baseline identity as development:adopt):
 *   --repository-key
 *   --plan-source-revision
 *   --source-plan-locator
 *   --baseline-source-locator
 */

import { runDevelopmentAdoptPreflight } from "./development-preflight.js";
import { parseDevelopmentPreflightAdoptCliArgv } from "./development-run-cli.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";

async function main(): Promise<void> {
  try {
    applyDevelopmentOperatorEnvironment(process.env);
    const request = parseDevelopmentPreflightAdoptCliArgv(process.argv.slice(2));
    const result = await runDevelopmentAdoptPreflight(request);
    process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
  } catch (error) {
    const message =
      error instanceof Error
        ? error.message
        : isOrchestrationBoundaryError(error)
          ? error.message
          : "development preflight failed";
    process.stderr.write(`${message}\n`);
    process.exitCode = 1;
  }
}

void main();
