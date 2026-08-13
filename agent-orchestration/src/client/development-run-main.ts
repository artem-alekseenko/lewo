/**
 * Campaign-plane CLI surface (TA016).
 *
 * Commands: start | query | result
 * Separate from workflow:* execution-plane CLI.
 */

import { createTemporalClient } from "./connection.js";
import { parseDevelopmentStartCliArgv } from "./development-run-cli.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunStatus,
} from "./development-run-query.js";
import { startDevelopmentRunWorkflow } from "./start-development-run.js";
import { isPlanAuthorityError } from "../plan/errors.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { DecodeError } from "../decode/errors.js";
import { StartRejectionError } from "../contracts/start-rejection.js";

function printJson(value: unknown): void {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

function printError(error: unknown): void {
  if (error instanceof StartRejectionError) {
    printJson({
      error: "start_rejection",
      code: error.code,
      message: error.message,
    });
    return;
  }
  if (isPlanAuthorityError(error)) {
    printJson({
      error: "plan_authority",
      code: error.code,
      message: error.message,
    });
    return;
  }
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
  printJson({ error: "failed", message });
}

async function cmdStart(argv: string[]): Promise<void> {
  const request = parseDevelopmentStartCliArgv(argv);
  const { client, config, connection } = await createTemporalClient();
  try {
    const response = await startDevelopmentRunWorkflow(client, config, request);
    printJson(response);
  } finally {
    await connection.close();
  }
}

async function cmdQuery(argv: string[]): Promise<void> {
  const workflowId = argv[0];
  if (typeof workflowId !== "string" || workflowId.length === 0) {
    throw new Error("usage: development:query <workflowId>");
  }
  if (argv.length > 1) {
    throw new Error("development:query accepts only <workflowId>");
  }
  const { client, connection } = await createTemporalClient();
  try {
    const status = await queryDevelopmentRunStatus(client, workflowId);
    printJson(status);
  } finally {
    await connection.close();
  }
}

async function cmdResult(argv: string[]): Promise<void> {
  const workflowId = argv[0];
  if (typeof workflowId !== "string" || workflowId.length === 0) {
    throw new Error("usage: development:result <workflowId>");
  }
  if (argv.length > 1) {
    throw new Error("development:result accepts only <workflowId>");
  }
  const { client, connection } = await createTemporalClient();
  try {
    const result = await getDevelopmentRunResult(client, workflowId);
    printJson(result);
  } finally {
    await connection.close();
  }
}

async function main(): Promise<void> {
  const [command, ...rest] = process.argv.slice(2);
  try {
    switch (command) {
      case "start":
        await cmdStart(rest);
        break;
      case "query":
        await cmdQuery(rest);
        break;
      case "result":
        await cmdResult(rest);
        break;
      default:
        throw new Error(
          "usage: development-run-cli <start|query|result> ...",
        );
    }
  } catch (error) {
    printError(error);
    process.exitCode = 1;
  }
}

void main();
