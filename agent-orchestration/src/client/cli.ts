import { randomUUID } from "node:crypto";
import { createTemporalClient } from "./connection.js";
import { requestRunTaskCancellation } from "./cancel.js";
import { parseQueryName, queryRunTaskWorkflow } from "./query.js";
import { isAuthorizeRerunRejectionError } from "../contracts/authorize-rerun-rejection.js";
import { isStartRejectionError } from "../contracts/start-rejection.js";
import { isOrchestrationBoundaryError } from "../storage/errors.js";
import { DecodeError } from "../decode/errors.js";
import { authorizeRerun } from "./authorize-rerun.js";
import { parseAuthorizeRerunCliArgv } from "./authorize-rerun-cli.js";
import { loadAuthorizedRerunBaseAuthority } from "./rerun-base-authority.js";
import { startRunTaskWorkflow } from "./start.js";
import { startCommitTaskWorkflow } from "./start-commit.js";

function usage(): never {
  console.error(`usage:
  workflow:start --repository-key <k> --task-key <k> --base-revision <sha> --request-correlation-id <uuid-v4> --orchestration-policy-version 1.0.0 --policy-version <v>
  workflow:rerun --repository-key <k> --task-key <k> --orchestration-policy-version 1.0.0 --policy-version <v>
  workflow:commit --source-workflow-id <id> --source-first-execution-run-id <run-id>
  workflow:query -- <workflow-id> <getRunStatus|getCurrentStage|getArtifactRefs|getAttemptSummary>
  workflow:cancel -- <workflow-id>`);
  process.exit(2);
}

function parseFlags(argv: string[]): Record<string, string> {
  const out: Record<string, string> = {};
  for (let i = 0; i < argv.length; i += 1) {
    const token = argv[i];
    if (token === undefined || !token.startsWith("--")) {
      continue;
    }
    const key = token.slice(2);
    const value = argv[i + 1];
    if (value === undefined || value.startsWith("--")) {
      throw new Error(`missing value for --${key}`);
    }
    out[key] = value;
    i += 1;
  }
  return out;
}

async function cmdStart(argv: string[]): Promise<void> {
  const flags = parseFlags(argv);
  const required = [
    "repository-key",
    "task-key",
    "base-revision",
    "request-correlation-id",
    "orchestration-policy-version",
    "policy-version",
  ] as const;
  for (const key of required) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  // Reject budget overrides if present on CLI.
  for (const banned of [
    "max-correction-attempts",
    "max-executor-render-attempts",
    "max-review-render-attempts",
    "execution-scope-key",
  ] as const) {
    if (banned in flags) {
      throw new Error(`forbidden flag --${banned}`);
    }
  }

  const { client, config, connection } = await createTemporalClient();
  try {
    const result = await startRunTaskWorkflow(client, config, {
      repositoryKey: flags["repository-key"]!,
      taskKey: flags["task-key"]!,
      baseRevision: flags["base-revision"]!,
      requestCorrelationId: flags["request-correlation-id"]!,
      orchestrationPolicyVersion: flags["orchestration-policy-version"]!,
      policyVersion: flags["policy-version"]!,
    });
    console.log(JSON.stringify(result, null, 2));
  } finally {
    await connection.close();
  }
}

async function cmdRerun(argv: string[]): Promise<void> {
  // Exact allowed flag set — parseFlags alone permits arbitrary keys.
  const rawRequest = parseAuthorizeRerunCliArgv(argv);

  const baseAuthority = loadAuthorizedRerunBaseAuthority();
  const { client, config, connection } = await createTemporalClient();
  try {
    // Structured operator audit record is the authorizeRerun response JSON
    // (no separate durable audit DB). Temporal Run IDs are observational only.
    const result = await authorizeRerun(client, config, rawRequest, {
      baseAuthority,
    });
    console.log(JSON.stringify(result, null, 2));
  } finally {
    await connection.close();
  }
}

async function cmdCommit(argv: string[]): Promise<void> {
  const flags = parseFlags(argv);
  for (const key of [
    "source-workflow-id",
    "source-first-execution-run-id",
  ] as const) {
    if (!(key in flags)) {
      throw new Error(`missing --${key}`);
    }
  }

  // Operator must not provide Git / acceptance authority overrides.
  for (const banned of [
    "accepted-revision",
    "base-revision",
    "repository-root",
    "target-ref",
    "commit-message",
    "author",
    "committer",
    "ready-for-commit",
  ] as const) {
    if (banned in flags) {
      throw new Error(`forbidden flag --${banned}`);
    }
  }

  const { client, config, connection } = await createTemporalClient();
  try {
    const result = await startCommitTaskWorkflow(client, config, {
      sourceWorkflowId: flags["source-workflow-id"]!,
      sourceFirstExecutionRunId: flags["source-first-execution-run-id"]!,
    });
    console.log(JSON.stringify(result, null, 2));
  } finally {
    await connection.close();
  }
}

async function cmdQuery(argv: string[]): Promise<void> {
  const workflowId = argv[0];
  const queryNameRaw = argv[1];
  if (!workflowId || !queryNameRaw) {
    usage();
  }
  const queryName = parseQueryName(queryNameRaw);
  const { client, connection } = await createTemporalClient();
  try {
    const result = await queryRunTaskWorkflow(client, workflowId, queryName);
    console.log(JSON.stringify(result, null, 2));
  } finally {
    await connection.close();
  }
}

async function cmdCancel(argv: string[]): Promise<void> {
  const workflowId = argv[0];
  if (!workflowId) {
    usage();
  }
  const { client, connection } = await createTemporalClient();
  try {
    const result = await requestRunTaskCancellation(client, workflowId);
    console.log(JSON.stringify(result, null, 2));
  } finally {
    await connection.close();
  }
}

async function main(): Promise<void> {
  const [, , command, ...rest] = process.argv;
  // Allow `npm run workflow:query -- getRunStatus` callers that pass `--`.
  const args = rest[0] === "--" ? rest.slice(1) : rest;

  switch (command) {
    case "start":
      await cmdStart(args);
      return;
    case "rerun":
      await cmdRerun(args);
      return;
    case "commit":
      await cmdCommit(args);
      return;
    case "query":
      await cmdQuery(args);
      return;
    case "cancel":
      await cmdCancel(args);
      return;
    case "gen-correlation-id":
      // Developer helper; not a substitute for start validation.
      console.log(randomUUID());
      return;
    default:
      usage();
  }
}

main().catch((error: unknown) => {
  if (isAuthorizeRerunRejectionError(error)) {
    console.error(
      JSON.stringify({
        authorizeRerunRejectionCode: error.code,
        message: error.message,
      }),
    );
  } else if (isStartRejectionError(error)) {
    console.error(JSON.stringify({ startRejectionCode: error.code, message: error.message }));
  } else if (isOrchestrationBoundaryError(error)) {
    console.error(JSON.stringify({ boundaryCode: error.code, message: error.message }));
  } else if (error instanceof DecodeError) {
    console.error(JSON.stringify({ decodeError: true, message: error.message }));
  } else {
    console.error(error instanceof Error ? error.message : String(error));
  }
  process.exitCode = 1;
});
