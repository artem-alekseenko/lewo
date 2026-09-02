/**
 * Campaign-plane CLI surface (TA016 / TA019).
 *
 * Commands: start | adopt | pause | resume | query | result
 * Separate from workflow:* execution-plane CLI.
 */

import { createTemporalClient } from "./connection.js";
import {
  parseDevelopmentAdoptCliArgv,
  parseDevelopmentPauseCliArgv,
  parseDevelopmentResumeCliArgv,
  parseDevelopmentStartCliArgv,
} from "./development-run-cli.js";
import {
  pauseDevelopmentRun,
  resumeDevelopmentRun,
} from "./development-run-control.js";
import {
  getDevelopmentRunResult,
  queryDevelopmentRunExecutionView,
} from "./development-run-query.js";
import {
  adoptDevelopmentRunWorkflow,
  startDevelopmentRunWorkflow,
} from "./start-development-run.js";
import { isPlanAuthorityError } from "../plan/errors.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { DecodeError } from "../decode/errors.js";
import { TokenAccountingUnsupportedError } from "../runtime/resource-accounting-capability.js";
import { StartRejectionError } from "../contracts/start-rejection.js";
import { DevelopmentCompletionBaselineError } from "../pure/development-completion-baseline.js";
import { DevelopmentRuntimeFreshnessError } from "../contracts/development-runtime-freshness.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";

function printJson(value: unknown): void {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

function printError(error: unknown): void {
  if (error instanceof DevelopmentRuntimeFreshnessError) {
    printJson({
      error: "development_runtime_freshness",
      code: error.code,
      message: error.message,
    });
    return;
  }
  if (error instanceof StartRejectionError) {
    printJson({
      error: "start_rejection",
      code: error.code,
      message: error.message,
    });
    return;
  }
  if (error instanceof DevelopmentCompletionBaselineError) {
    printJson({
      error: "development_completion_baseline",
      kind: error.kind,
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
  if (error instanceof TokenAccountingUnsupportedError) {
    printJson({
      error: "token_accounting_unsupported",
      code: error.code,
      message: error.message,
    });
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

async function cmdAdopt(argv: string[]): Promise<void> {
  const request = parseDevelopmentAdoptCliArgv(argv);
  const { client, config, connection } = await createTemporalClient();
  try {
    const response = await adoptDevelopmentRunWorkflow(client, config, request);
    printJson(response);
  } finally {
    await connection.close();
  }
}

async function cmdPause(argv: string[]): Promise<void> {
  const request = parseDevelopmentPauseCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    const response = await pauseDevelopmentRun(client, request.workflowId);
    printJson(response);
  } finally {
    await connection.close();
  }
}

async function cmdResume(argv: string[]): Promise<void> {
  const request = parseDevelopmentResumeCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    const response = await resumeDevelopmentRun(client, request.workflowId);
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
    const view = await queryDevelopmentRunExecutionView(client, workflowId);
    printJson(view);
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
  applyDevelopmentOperatorEnvironment(process.env);
  const [command, ...rest] = process.argv.slice(2);
  try {
    switch (command) {
      case "start":
        await cmdStart(rest);
        break;
      case "adopt":
        await cmdAdopt(rest);
        break;
      case "pause":
        await cmdPause(rest);
        break;
      case "resume":
        await cmdResume(rest);
        break;
      case "query":
        await cmdQuery(rest);
        break;
      case "result":
        await cmdResult(rest);
        break;
      default:
        throw new Error(
          "usage: development-run-cli <start|adopt|pause|resume|query|result> ...",
        );
    }
  } catch (error) {
    printError(error);
    process.exitCode = 1;
  }
}

void main();
