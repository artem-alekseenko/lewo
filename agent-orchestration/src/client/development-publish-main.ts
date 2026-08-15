/**
 * Explicit opt-in remote publication CLI (TA018).
 *
 * usage:
 *   development:publish -- --source-workflow-id <DevelopmentRunWorkflowId>
 */

import { createTemporalClient } from "./connection.js";
import { parseDevelopmentPublishCliArgv } from "./development-publish-cli.js";
import { startRemotePublicationWorkflow } from "./start-publication.js";
import { DecodeError } from "../decode/errors.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";

function printJson(value: unknown): void {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

function printError(error: unknown): void {
  if (isOrchestrationBoundaryError(error)) {
    printJson({
      error: "orchestration_boundary",
      code: error.code,
      message: error.message,
    });
    return;
  }
  if (error instanceof DecodeError) {
    printJson({ error: "decode", message: error.message });
    return;
  }
  const message = error instanceof Error ? error.message : String(error);
  const code = message.startsWith("publication_")
    ? message.split(":")[0]
    : undefined;
  printJson({
    error: "failed",
    ...(code !== undefined ? { code } : {}),
    message,
  });
}

async function main(): Promise<void> {
  try {
    // Non-secret Temporal/repo defaults only — never synthesizes publication
    // credentials or remote secrets (those remain explicit + fail-closed).
    applyDevelopmentOperatorEnvironment(process.env);
    const request = parseDevelopmentPublishCliArgv(process.argv.slice(2));
    const { client, config, connection } = await createTemporalClient();
    try {
      const response = await startRemotePublicationWorkflow(client, config, {
        sourceDevelopmentRunWorkflowId: request.sourceDevelopmentRunWorkflowId,
      });
      printJson(response);
    } finally {
      await connection.close();
    }
  } catch (error) {
    printError(error);
    process.exitCode = 1;
  }
}

main();
