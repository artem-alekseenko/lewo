/**
 * CLI entry: npm run development:models -- show|init|set|audit
 *
 * Never starts Temporal or development runtime. Never invokes model inference.
 */

import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import {
  auditDevelopmentModels,
  initDevelopmentModels,
  setDevelopmentModelRole,
  showDevelopmentModels,
} from "./development-models.js";
import {
  parseDevelopmentModelsAuditArgv,
  parseDevelopmentModelsInitArgv,
  parseDevelopmentModelsSetArgv,
} from "./development-models-cli.js";

async function main(): Promise<void> {
  try {
    applyDevelopmentOperatorEnvironment(process.env);
    const command = process.argv[2];
    if (command === "show") {
      if (process.argv.length > 3) {
        throw new Error("development:models show takes no flags");
      }
      const result = showDevelopmentModels(process.env);
      process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
      if (result.configurationSource === "corrupt") {
        process.exitCode = 1;
      }
      return;
    }
    if (command === "init") {
      const request = parseDevelopmentModelsInitArgv(process.argv.slice(3));
      const result = initDevelopmentModels(request, process.env);
      process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
      return;
    }
    if (command === "set") {
      const request = parseDevelopmentModelsSetArgv(process.argv.slice(3));
      const result = setDevelopmentModelRole(request, process.env);
      process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
      return;
    }
    if (command === "audit") {
      const request = parseDevelopmentModelsAuditArgv(process.argv.slice(3));
      const result = auditDevelopmentModels({
        env: process.env,
        ...(request.taskKey !== undefined ? { taskKey: request.taskKey } : {}),
      });
      process.stdout.write(`${JSON.stringify(result, null, 2)}\n`);
      return;
    }
    throw new Error(
      "usage: development-models-main.js <show|init|set|audit> [flags]",
    );
  } catch (error) {
    const message =
      error instanceof Error
        ? error.message
        : isOrchestrationBoundaryError(error)
          ? error.message
          : "development:models failed";
    process.stderr.write(`${message}\n`);
    process.exitCode = 1;
  }
}

void main();
