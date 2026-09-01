/**
 * CLI: development:budget show | set-cap | set-policy | sync-defaults
 *
 * set-policy is the canonical mutation surface (caps and/or threshold).
 * set-cap remains a hard-cap-only alias.
 * sync-defaults copies the current Node config constant through Temporal Update.
 */

import { createTemporalClient } from "./connection.js";
import {
  parseDevelopmentBudgetSetCapCliArgv,
  parseDevelopmentBudgetSetPolicyCliArgv,
  parseDevelopmentBudgetShowCliArgv,
  parseDevelopmentBudgetSyncDefaultsCliArgv,
} from "./development-run-cli.js";
import {
  policyUpdateFromSetPolicyCli,
  setDevelopmentRunBudgetCapUpdate,
  showDevelopmentRunBudget,
  syncDevelopmentRunBudgetDefaults,
} from "./development-budget.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";
import { DecodeError } from "../decode/errors.js";

function printJson(value: unknown): void {
  process.stdout.write(`${JSON.stringify(value, null, 2)}\n`);
}

function printError(error: unknown): void {
  if (error instanceof DecodeError) {
    printJson({ error: "decode", message: error.message });
    return;
  }
  const message = error instanceof Error ? error.message : String(error);
  printJson({ error: "failed", message });
}

async function cmdShow(argv: string[]): Promise<void> {
  const request = parseDevelopmentBudgetShowCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    printJson(await showDevelopmentRunBudget(client, request.workflowId));
  } finally {
    await connection.close();
  }
}

async function cmdSetCap(argv: string[]): Promise<void> {
  const request = parseDevelopmentBudgetSetCapCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    printJson(
      await setDevelopmentRunBudgetCapUpdate(client, request.workflowId, {
        ...(request.maxProviderInvocationAttempts !== undefined
          ? {
              maxProviderInvocationAttempts:
                request.maxProviderInvocationAttempts,
            }
          : {}),
        ...(request.maxTotalTokens !== undefined
          ? { maxTotalTokens: request.maxTotalTokens }
          : {}),
      }),
    );
  } finally {
    await connection.close();
  }
}

async function cmdSetPolicy(argv: string[]): Promise<void> {
  const request = parseDevelopmentBudgetSetPolicyCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    printJson(
      await setDevelopmentRunBudgetCapUpdate(
        client,
        request.workflowId,
        policyUpdateFromSetPolicyCli(request),
      ),
    );
  } finally {
    await connection.close();
  }
}

async function cmdSyncDefaults(argv: string[]): Promise<void> {
  const request = parseDevelopmentBudgetSyncDefaultsCliArgv(argv);
  const { client, connection } = await createTemporalClient();
  try {
    printJson(
      await syncDevelopmentRunBudgetDefaults(client, request.workflowId),
    );
  } finally {
    await connection.close();
  }
}

async function main(argv: string[]): Promise<number> {
  applyDevelopmentOperatorEnvironment(process.env);
  const command = argv[0];
  const rest = argv.slice(1);
  try {
    if (command === "show") {
      await cmdShow(rest);
      return 0;
    }
    if (command === "set-cap") {
      await cmdSetCap(rest);
      return 0;
    }
    if (command === "set-policy") {
      await cmdSetPolicy(rest);
      return 0;
    }
    if (command === "sync-defaults") {
      await cmdSyncDefaults(rest);
      return 0;
    }
    throw new Error(
      "usage: development:budget show|set-cap|set-policy|sync-defaults --workflow-id <id> ...",
    );
  } catch (error) {
    printError(error);
    return 1;
  }
}

void main(process.argv.slice(2)).then((code) => {
  process.exitCode = code;
});
