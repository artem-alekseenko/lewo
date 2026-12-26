/**
 * CLI: development:reset
 *
 *   npm run development:reset                     print what is deleted and kept
 *   npm run development:reset -- --apply <digest> delete the printed list
 *
 * Temporal must run (temporal:up), because only it knows the open campaigns.
 */

import { spawnSync } from "node:child_process";
import path from "node:path";
import { applyDevelopmentLocalDefaults } from "../runtime/development-local-defaults.js";
import { createTemporalClient } from "./connection.js";
import {
  applyDevelopmentReset,
  developmentResetRefusals,
  planDevelopmentReset,
} from "./development-reset.js";
import {
  readDevelopmentRuntimeState,
  resolveDevelopmentRuntimePackageRoot,
} from "./development-runtime.js";

function parseApprovedDigest(argv: readonly string[]): string | null {
  if (argv.length === 0) {
    return null;
  }
  const [flag, digest] = argv;
  if (argv.length === 2 && flag === "--apply" && digest !== undefined) {
    return digest;
  }
  throw new Error("usage: development:reset [-- --apply <digest>]");
}

async function listOpenWorkflowIds(): Promise<string[]> {
  const { client, connection } = await createTemporalClient().catch(
    (error: unknown) => {
      throw new Error(
        `cannot read the open campaigns, run temporal:up first (${error instanceof Error ? error.message : String(error)})`,
      );
    },
  );
  try {
    const ids: string[] = [];
    for await (const workflow of client.workflow.list({
      query: 'ExecutionStatus = "Running"',
    })) {
      ids.push(workflow.workflowId);
    }
    return ids.sort();
  } finally {
    await connection.close();
  }
}

function resetTemporalHistory(): void {
  const script = path.join(
    resolveDevelopmentRuntimePackageRoot(),
    "scripts/temporal-stack.cjs",
  );
  const result = spawnSync(process.execPath, [script, "reset"], {
    stdio: ["ignore", 2, 2],
  });
  if (result.status !== 0) {
    throw new Error("the Temporal reset failed; no file was deleted");
  }
}

async function main(): Promise<void> {
  const approvedDigest = parseApprovedDigest(process.argv.slice(2));
  const env = applyDevelopmentLocalDefaults();
  const storageRoot = env.LEWO_STORAGE_ROOT!;
  const repositoryRoot = env.LEWO_REPOSITORY_ROOT!;
  const plan = planDevelopmentReset({ storageRoot, repositoryRoot });
  const state = {
    openWorkflowIds: await listOpenWorkflowIds(),
    runtimeState: readDevelopmentRuntimeState(storageRoot).kind,
  };
  if (approvedDigest !== null) {
    applyDevelopmentReset({
      plan,
      approvedDigest,
      state,
      repositoryRoot,
      resetTemporalHistory,
    });
  }
  process.stdout.write(
    `${JSON.stringify(
      {
        applied: approvedDigest !== null,
        ...plan,
        refusals: approvedDigest === null ? developmentResetRefusals(plan, state) : [],
      },
      null,
      2,
    )}\n`,
  );
}

main().catch((error: unknown) => {
  process.stderr.write(
    `development:reset: ${error instanceof Error ? error.message : String(error)}\n`,
  );
  // A failed connection keeps retrying in the background.
  process.exit(1);
});
