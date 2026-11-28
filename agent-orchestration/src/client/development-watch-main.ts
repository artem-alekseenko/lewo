/**
 * CLI entry: npm run development:watch -- <campaignWorkflowId> [--interval-seconds N]
 *
 * Prints one line per campaign/task stage change and a short summary of every
 * new review. Exits 0 when the campaign closes, 2 when it pauses. On a paused
 * task stop it exports the continuation snapshot to a `wip/<feature>/…` branch.
 * Never starts, resumes or signals workflows and never invokes a model.
 */

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { createTemporalClient } from "./connection.js";
import { queryDevelopmentRunExecutionView } from "./development-run-query.js";
import type { DevelopmentRunStatus } from "../contracts/development-run.js";
import { lintCommitMessage } from "../commit/lint-message.js";
import { campaignCommitTaskId } from "../pure/commit-message.js";
import {
  exportSnapshotToBranch,
  followUpEntry,
  formatWatchLine,
  listNewReviewArtifacts,
  runTaskWorkflowIdFor,
  summarizeReviewResult,
  watchKey,
  wipBranchName,
  type WatchSnapshot,
} from "./development-watch.js";
import { applyDevelopmentOperatorEnvironment } from "../runtime/development-operator-environment.js";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

function parseArgs(argv: string[]): { workflowId: string; intervalMs: number } {
  const workflowId = argv[0];
  if (workflowId === undefined || workflowId.startsWith("--")) {
    throw new Error("usage: development:watch -- <campaignWorkflowId> [--interval-seconds N]");
  }
  let intervalMs = 20_000;
  const flag = argv.indexOf("--interval-seconds");
  if (flag !== -1) {
    const seconds = Number(argv[flag + 1]);
    if (!Number.isInteger(seconds) || seconds < 5) {
      throw new Error("--interval-seconds must be an integer >= 5");
    }
    intervalMs = seconds * 1000;
  }
  return { workflowId, intervalMs };
}

interface StoppedTask {
  executionScopeKey?: string;
  outcome?: string;
  kind?: string;
  workflowFailureCode?: string;
  workflowBlockCode?: string;
  continuationScope?: {
    sourceBaseRevision?: string;
    snapshot?: { objectId?: string; treeRevision?: string };
  };
}

function currentFeature(): string {
  return execFileSync("git", ["symbolic-ref", "--short", "HEAD"], { encoding: "utf8" }).trim();
}

function followUpsFile(storageRoot: string): string {
  return path.join(storageRoot, "followups", `${currentFeature()}.md`);
}

function exportStoppedTask(
  task: StoppedTask,
  taskKey: string,
  plan: Pick<DevelopmentRunStatus, "sourcePlanLocator" | "planDigest">,
  storageRoot: string,
): void {
  const snapshot = task.continuationScope?.snapshot;
  const base = task.continuationScope?.sourceBaseRevision;
  if (snapshot?.objectId === undefined || snapshot.treeRevision === undefined ||
      base === undefined || task.executionScopeKey === undefined) {
    process.stdout.write("no continuation snapshot to export\n");
    return;
  }
  const repositoryRoot = execFileSync("git", ["rev-parse", "--show-toplevel"], { encoding: "utf8" }).trim();
  const branch = wipBranchName(currentFeature(), taskKey, task.executionScopeKey);
  const id = campaignCommitTaskId({ ...plan, taskKey });
  const message = [
    `chore(agent): save unaccepted task snapshot (${id})`,
    "",
    `LEWO-Snapshot: ${snapshot.objectId}`,
  ].join("\n");
  lintCommitMessage(message);
  exportSnapshotToBranch({
    repositoryRoot,
    snapshotTarPath: path.join(storageRoot, "cap", "snapshot-objects", "snapshots", "objects", snapshot.objectId),
    baseRevision: base,
    expectedTreeRevision: snapshot.treeRevision,
    branch,
    message,
  });
  process.stdout.write(`unaccepted work saved as branch ${branch}\n`);
}

async function main(): Promise<void> {
  applyDevelopmentOperatorEnvironment(process.env);
  const { workflowId, intervalMs } = parseArgs(process.argv.slice(2));
  const storageRoot = process.env.LEWO_STORAGE_ROOT;
  if (storageRoot === undefined || !fs.existsSync(storageRoot)) {
    throw new Error("LEWO_STORAGE_ROOT is not available");
  }
  const { client, connection } = await createTemporalClient();
  let lastKey = "";
  let reviewsSince = Date.now();
  try {
    for (;;) {
      const view = await queryDevelopmentRunExecutionView(client, workflowId);
      if (view.kind === "closed") {
        process.stdout.write(`campaign closed: ${JSON.stringify(view.result)}\n`);
        return;
      }
      const status = view.status;
      let taskStage: string | null = null;
      let correctionAttempts: number | null = null;
      let reviewAttempt: number | null = null;
      if (status.activeTaskKey !== null && status.stage === "TASK_RUNNING") {
        try {
          const child = client.workflow.getHandle(runTaskWorkflowIdFor(workflowId, status.activeTaskKey));
          const run = await child.query<{ stage: string }>("getRunStatus");
          const attempts = await child.query<{ correctionAttempts: number; logicalReviewAttempt: number }>(
            "getAttemptSummary",
          );
          taskStage = run.stage;
          correctionAttempts = attempts.correctionAttempts;
          reviewAttempt = attempts.logicalReviewAttempt;
        } catch {
          // Child not started or already closed; campaign line is enough.
        }
      }
      const snapshot: WatchSnapshot = {
        campaignStage: status.stage,
        activeTaskKey: status.activeTaskKey,
        completedCount: status.completedCount,
        pauseReason: status.pauseReason,
        taskStage,
        correctionAttempts,
        reviewAttempt,
      };
      const key = watchKey(snapshot);
      if (key !== lastKey) {
        process.stdout.write(`${formatWatchLine(snapshot)}\n`);
        lastKey = key;
      }
      for (const artifact of listNewReviewArtifacts(storageRoot, reviewsSince)) {
        try {
          const bytes = fs.readFileSync(artifact.path);
          process.stdout.write(`${summarizeReviewResult(bytes)}\n`);
          const followUp = followUpEntry(bytes);
          if (followUp !== null) {
            const file = followUpsFile(storageRoot);
            fs.mkdirSync(path.dirname(file), { recursive: true });
            fs.appendFileSync(file, `${followUp}\n`);
            process.stdout.write(`follow-ups recorded in ${file}\n`);
          }
        } catch {
          process.stdout.write(`review artifact unreadable: ${artifact.path}\n`);
        }
        reviewsSince = Math.max(reviewsSince, artifact.mtimeMs);
      }
      if (status.campaignStatus === "paused") {
        if (status.sourceRunTaskWorkflowId !== null && status.activeTaskKey !== null) {
          try {
            const result = (await client.workflow
              .getHandle(status.sourceRunTaskWorkflowId)
              .result()) as StoppedTask;
            process.stdout.write(
              `task ${status.activeTaskKey} stopped: outcome=${result.outcome} kind=${result.kind ?? "-"} code=${result.workflowBlockCode ?? result.workflowFailureCode ?? "-"}\n`,
            );
            exportStoppedTask(result, status.activeTaskKey, status, storageRoot);
          } catch (error) {
            process.stdout.write(`could not read stopped task: ${error instanceof Error ? error.message : String(error)}\n`);
          }
        }
        process.stdout.write(`campaign paused (${status.pauseReason}); resume with development:resume -- --workflow-id ${workflowId}\n`);
        process.exitCode = 2;
        return;
      }
      await sleep(intervalMs);
    }
  } finally {
    await connection.close();
  }
}

main().catch((error: unknown) => {
  process.stderr.write(`${error instanceof Error ? error.message : String(error)}\n`);
  process.exitCode = 1;
});
